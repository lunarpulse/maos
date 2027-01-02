#![forbid(unsafe_code)]

//! Story 25.1 (S1) — the I1–I14 observation producers behind `maos verify`.
//!
//! The 21-10 predicates are pure functions over typed observations. Each producer
//! here drives the real production adapter named in its [`Spec`] over bounded,
//! isolated, throwaway state under the verify scratch directory and hands the
//! observation it measured to the unchanged `maos_domain::invariants::iN::check`.
//! Nothing is read from the buyer's prior history and nothing is inferred
//! install-wide from a sample (D-25-1-01 A). A producer that cannot measure
//! non-vacuous evidence returns [`Unavailable`], which the verifier reports as
//! SKIPPED: an empty vector or a fabricated count is never a pass. I9 has no
//! on-host producer (its scanner is a source-tree gate); it reads the
//! build-time install record instead (see `verify::i9_record`).

use std::path::Path;
use std::sync::Arc;

use maos_domain::invariants::Violation;

use crate::effective_settings::EffectiveSettings;

/// The producer could not measure non-vacuous evidence; the leg is SKIPPED.
#[derive(Debug)]
pub struct Unavailable(pub String);

/// What a producer measured and how the unchanged predicate judged it.
#[derive(Debug)]
pub struct Measured {
    pub judged: Result<(), Violation>,
    /// Counts only (no payloads, no paths): what the observation contained.
    pub evidence: String,
}

pub type Produced = Result<Measured, Unavailable>;

/// One invariant's stable identity, adapter, scope and recorded limit.
pub struct Spec {
    pub id: &'static str,
    pub invariant: &'static str,
    pub meaning: &'static str,
    pub adapter: &'static str,
    pub limit: &'static str,
    /// Measures one leg over `&Path` (the verify scratch) and a read-only view of the effective Host
    /// settings, resolved the way `maos serve` resolves them (E35 C-8).
    pub produce: fn(&Path, &EffectiveSettings) -> Produced,
}

/// The one inventory: stdout, the signed report and the tests all read this list.
pub const SPECS: [Spec; 20] = [
    Spec {
        id: "invariant.i1",
        invariant: "I1",
        meaning: "no external effect without a registry-verified, in-scope token",
        adapter: "CapabilityRegistryAdapter issue/verify over real Ed25519 tokens",
        limit: "isolated registry with two declared manifests; not the live registry",
        produce: i1,
    },
    Spec {
        id: "invariant.i2",
        invariant: "I2",
        meaning: "no frame delivered without a Transparency Log row first",
        adapter: "IacBusAdapter::deliver over a writable and a read-only log",
        limit: "isolated bus and logs; the buyer's log is not read",
        produce: i2,
    },
    Spec {
        id: "invariant.i3",
        invariant: "I3",
        meaning: "origin stamps agree across sender, log and receiver; no forged origin",
        adapter: "IacFrame::stamp_as_spirit and IacBusAdapter::deliver_typed",
        limit: "isolated bus; sampled frames, not install-wide traffic",
        produce: i3,
    },
    Spec {
        id: "invariant.i4",
        invariant: "I4",
        meaning: "every approval has actor, target and a decision-log row",
        adapter: "maos_cli apply_skill_decision over a real Transparency Log",
        limit: "skill-admission approvals only; other approval surfaces are not sampled",
        produce: i4,
    },
    Spec {
        id: "invariant.i5",
        invariant: "I5",
        meaning: "private memory never crosses Spirits; writes stay in their namespace",
        adapter: "MemoryManagerAdapter across two boots over one disk",
        limit: "isolated memory store; FR13 quarantine half not covered",
        produce: i5,
    },
    Spec {
        id: "invariant.i6",
        invariant: "I6",
        meaning: "a hot swap keeps tokens and frames and accepts only a compatible schema",
        adapter: "UpgradeOrchestrator and HotSwapCoordinator",
        limit: "in-process witness Spirit; spawned Spirits are covered elsewhere",
        produce: i6,
    },
    Spec {
        id: "invariant.i7",
        invariant: "I7",
        meaning: "telemetry reaches only subscribed topics; a halt run-up is observable",
        adapter: "CapabilityRegistryAdapter::set_scalar, TelemetryStreamAdapter, invoke_halt",
        limit: "isolated telemetry bus; not the live stream",
        produce: i7,
    },
    Spec {
        id: "invariant.i8",
        invariant: "I8",
        meaning: "a frame crosses hosts only with sender policy and receiver acceptance",
        adapter: "A2ARouterCore prepare_outbound then handle_intake",
        limit: "loopback peer in-process; no network crossing",
        produce: i8,
    },
    Spec {
        id: "invariant.i10",
        invariant: "I10",
        meaning: "transitions journaled and rehydrated; crashes detected in budget with orphans",
        adapter: "JournalAdapter and CrashDetector",
        limit: "isolated journal and one witness crash; detection budget is the witness's",
        produce: i10,
    },
    Spec {
        id: "invariant.i11",
        invariant: "I11",
        meaning: "a persisted digest has a flattened source chain; chainless is refused",
        adapter: "DistillateWriter::write_distillate",
        limit: "isolated log and memory",
        produce: i11,
    },
    Spec {
        id: "invariant.i12",
        invariant: "I12",
        meaning: "decision frames carry the digests the Spirit declared in context",
        adapter: "memory_backed_digest_provider and decorate_decision_frame",
        limit: "isolated memory; four witness Spirits",
        produce: i12,
    },
    Spec {
        id: "invariant.i13",
        invariant: "I13",
        meaning: "digest lineage is the union of source intents and gated by the consumer set",
        adapter: "DistillateWriter write_distillate and admit_for_consumer",
        limit: "isolated log; three witness intents",
        produce: i13,
    },
    Spec {
        id: "invariant.i14",
        invariant: "I14",
        meaning: "a swap carries every pending halt and needs a compatible successor",
        adapter: "HotSwapPrecheck, UpgradeOrchestrator and HaltRegistry",
        limit: "in-process witness Spirit",
        produce: i14,
    },
    // E35 C-8: a claim leg reuses `Spec`; `invariant` names the hole and a failure is a `Violation`
    // whose `rule` is the claim that did not hold.
    Spec {
        id: "claim.hole4.publisher_pin",
        invariant: "hole 4",
        meaning: "a package re-signed and its registry-root ledger rewritten still cannot run an installed Spirit",
        adapter: "installed_spirits::anchored_pin over a PublisherPins file, with verify_installed_launch over a scratch registry root",
        limit: "scratch registry root and scratch pins; the Host's own pins file is only reported, never judged",
        produce: hole4,
    },
    Spec {
        id: "claim.hole1.outbound",
        invariant: "hole 1",
        meaning: "an undeclared private or loopback answer is refused on every outbound path, HTTP and raw stream",
        adapter: "outbound_io::for_class and registry_port for each HTTP class, Allowance vetting (VettedAddrs) for each stream class, over a fixture resolver",
        limit: "a fixture resolver and scratch declarations; no connection is made, and the Host's own declarations are only counted per class, never judged",
        produce: hole1,
    },
    Spec {
        id: "claim.hole3.metering",
        invariant: "hole 3",
        meaning: "an unbudgeted Spirit under refuse, a zero budget and an over-budget Worker attempt are each refused before any provider spend",
        adapter: "BudgetGate::standing, BudgetControl::resolve (the router guard) and WorkerMeter::begin over a scratch ledger",
        limit: "scratch ledger and scratch policy; the Host's own policy and ledger are only counted, never judged, and an unbudgeted Spirit is refused only where the Host sets budget_refusal = refuse",
        produce: hole3,
    },
    Spec {
        id: "claim.hole5.launch_parity",
        invariant: "hole 5",
        meaning: "the launch gate list a validation runs and the one installed boot runs give the same verdict for an accepted package and for each refused one",
        adapter: "launch_preflight::evaluate and InstalledSpirits::boot over a scratch kernel and scratch registry root, with the production runner compile child where it can run, else the runner's own compile_check",
        limit: "scratch kernel, registry root and pins; the compile gate is the production sandboxed runner child when maos-wasm-runner sits beside this executable and can start, otherwise the runner's compile_check in this process (the evidence says which; the gate itself is witnessed by launch_compile_35_7 and launch_parity_35_7); the accepted witness boots without session dependencies and reads spawned_surface_unsupported as accepted, so it never reaches the scheduler admission of admit_launched (launch_parity_35_7 covers real admission); the Host's own packages are never judged; without the network and wasm-host features the leg judges the order of the pin and budget gates only",
        produce: hole5,
    },
    Spec {
        id: "claim.hole2.operator",
        invariant: "hole 2",
        meaning: "an off-host operator reaches the Host only with a verified per-request assertion: a request carrying a bearer is refused 400 and one carrying no assertion is refused 401, over TLS",
        adapter: "HostConfig::load_with for [host.remote_door], and the production tls_listener SyncDriver with the DoorHandler in RemoteAssertion mode over a scratch certificate and a scripted verifier",
        limit: "loopback listener, scratch certificate and scripted verifier; the Host's own table and certificate are never read, only its SSO state is reported; a build without online adapters reports the loader's remote_door_unsupported_build refusal instead of a TLS exchange",
        produce: crate::verify_hole2::hole2,
    },
    Spec {
        id: "claim.hole6.door_idempotency",
        invariant: "hole 6",
        meaning: "a keyed ask retried concurrently, after a restart or after a lost receipt returns its one task, and a changed request is a conflict",
        adapter: "OperatorDoor::admit and submit for `ask`, over DirectedTasks, KernelTaskHost and a sealed TaskStore on scratch paths",
        limit: "scratch kernel, store and log in one process: a restart is the Host's objects rebuilt over them; kills at each boundary are graded by the task-crash suite on a crash-points build",
        produce: crate::verify_intake::hole6,
    },
    Spec {
        id: "claim.hole7.a2a_message_id",
        invariant: "hole 7",
        meaning: "an A2A peer that repeats a messageId concurrently or after a restart gets its one task; another peer or Spirit is another scope and changed content is InvalidParams",
        adapter: "A2aAuthority::authorize and send_message over DirectedTasks and a sealed TaskStore on scratch paths",
        limit: "scratch A2A table, store and log in one process; no TLS listener or wire is exercised, only the listener's error mapping where the build has one",
        produce: crate::verify_intake::hole7,
    },
];

/// Every `invariant.iN` leg id in order, I9 included (its record is read by `verify`).
pub const I9_ID: &str = "invariant.i9";

fn rng(seed: u64) -> impl FnMut() -> u64 {
    let mut state = seed;
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    }
}

trait Step<T> {
    fn step(self, what: &str) -> Result<T, Unavailable>;
}

impl<T, E> Step<T> for Result<T, E> {
    fn step(self, what: &str) -> Result<T, Unavailable> {
        self.map_err(|_| Unavailable(format!("{what} failed")))
    }
}

impl<T> Step<T> for Option<T> {
    fn step(self, what: &str) -> Result<T, Unavailable> {
        self.ok_or_else(|| Unavailable(format!("{what} failed")))
    }
}

fn vacuous(what: &str) -> Unavailable {
    Unavailable(format!("no evidence: {what}"))
}

/// A recorded violation is a verdict and wins over evidence sufficiency: only a
/// run that violated nothing may be "insufficient" (SKIPPED).
fn decide(
    judged: Result<(), Violation>,
    evidence: String,
    sufficient: bool,
    needs: &str,
) -> Produced {
    if judged.is_ok() && !sufficient {
        return Err(vacuous(needs));
    }
    Ok(Measured { judged, evidence })
}

fn current_thread() -> Result<tokio::runtime::Runtime, Unavailable> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .step("runtime")
}

pub(crate) fn multi_thread() -> Result<tokio::runtime::Runtime, Unavailable> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .step("runtime")
}

pub(crate) fn scratch(base: &Path, name: &str) -> Result<std::path::PathBuf, Unavailable> {
    let dir = base.join(name);
    std::fs::create_dir_all(&dir).step("scratch directory")?;
    Ok(dir)
}

// ─── I1 ────────────────────────────────────────────────────────────────────

fn registry(
    manifests: &[(u32, Vec<maos_domain::invariants::i1::Scope>)],
    telemetry: Arc<maos_kernel_core::telemetry::TelemetryStreamAdapter>,
) -> Result<maos_kernel_core::capability::CapabilityRegistryAdapter, Unavailable> {
    use maos_domain::invariants::i9::SandboxTier;
    use maos_kernel_core::capability::{cap_audit, cap_policy, cap_quota, cap_tokens};
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).step("signing seed")?;
    let policy = cap_policy::PolicyTable::new();
    let mut inner = cap_policy::PolicyTableInner::default();
    for (pid, scopes) in manifests {
        inner.manifest_scopes.insert(
            *pid,
            cap_policy::ManifestCapabilityScope {
                scopes: scopes.clone(),
                declared_tier: SandboxTier(0),
                trust_tier: cap_policy::decision::TrustTier::Verified,
            },
        );
    }
    policy.update(inner);
    Ok(
        maos_kernel_core::capability::CapabilityRegistryAdapter::new(
            crate::crypto_provider::ring_provider(),
            cap_tokens::Ed25519SigningKey::new(seed),
            0x25_01,
            Arc::new(policy),
            cap_audit::channel().0,
            cap_quota::CapQuotaTracker::new(),
            Arc::new(maos_kernel_core::capability::WorkingMemoryStore::new()),
            telemetry,
        ),
    )
}

fn i1(_: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::invariants::i1::{
        check, CapabilityToken, Effect, IntentClass, Observation, Scope, TokenId,
    };
    use maos_domain::invariants::i9::SandboxTier;
    use maos_kernel_core::capability::{cap_tokens, CapabilityRegistryPort};
    const POSTURE: [u8; 32] = [1u8; 32];
    let fs_read = |s: &str| Scope::FsRead { subtree: s.into() };
    let net = |d: &str| Scope::NetHttps { domain: d.into() };
    let exec = |b: &str| Scope::ProcExec { binary: b.into() };
    let manifests = vec![
        (
            7,
            vec![
                fs_read("/tmp"),
                net("api.example.com"),
                Scope::SubSpiritSpawn {
                    class: "worker".into(),
                },
            ],
        ),
        (8, vec![exec("/bin/ls")]),
    ];
    let pool = [
        (7, fs_read("/tmp")),
        (7, fs_read("/tmp/work/a.txt")),
        (7, fs_read("/tmp/../etc/shadow")),
        (7, fs_read("/etc/passwd")),
        (
            7,
            Scope::FsWrite {
                subtree: "/tmp".into(),
            },
        ),
        (7, net("api.example.com")),
        (7, net("evil.example.com")),
        (7, exec("/bin/sh")),
        (8, exec("/bin/ls")),
        (8, exec("/bin/sh")),
        (8, fs_read("/tmp")),
    ];
    cap_tokens::init_monotonic_base();
    let adapter = registry(&manifests, Arc::default())?;
    let mut next = rng(0xC0FFEE);
    let (mut allowed, mut refused, mut forged_refused) = (0u32, 0u32, 0u32);
    let mut judged = Ok(());
    for n in 0..40 {
        let (pid, scope) = pool[(next() % pool.len() as u64) as usize].clone();
        let mut effects = Vec::new();
        if n % 4 == 3 {
            let mut id = [0u8; 16];
            id[..8].copy_from_slice(&next().to_le_bytes());
            let forged = CapabilityToken::new(TokenId(id), pid, u64::MAX, [7u8; 64]);
            if adapter.verify(&forged, POSTURE, SandboxTier(2)).is_ok() {
                effects.push(Effect {
                    requested: scope.clone(),
                    verified: None,
                });
            } else {
                forged_refused += 1;
            }
        } else if let Ok(token) =
            adapter.issue(pid, scope.clone(), 60, POSTURE, IntentClass::Standard)
        {
            if adapter.verify(&token, POSTURE, SandboxTier(2)).is_ok() {
                allowed += 1;
                effects.push(Effect {
                    requested: scope.clone(),
                    verified: Some(scope),
                });
            }
        } else {
            refused += 1;
        }
        let declared = manifests
            .iter()
            .find_map(|(p, d)| (*p == pid).then(|| d.clone()))
            .unwrap_or_default();
        let result = check(&Observation { declared, effects });
        if judged.is_ok() {
            judged = result;
        }
    }
    decide(
        judged,
        format!("{allowed} allowed, {refused} refused, {forged_refused} forged refused"),
        allowed > 0 && refused > 0 && forged_refused > 0,
        "needs allowed, refused and forged attempts",
    )
}

/// A halt run-up is evidence only when the threshold crossing produced a
/// confirmed halt; the telemetry counts alone never stand in for one.
fn record_run_up(
    confirmed: bool,
    written: u32,
    observed: u32,
) -> Option<maos_domain::invariants::i7::Halt> {
    confirmed.then_some(maos_domain::invariants::i7::Halt { written, observed })
}

fn i7_judged(
    unhalted: usize,
    deliveries: Vec<maos_domain::invariants::i7::Delivery>,
    halts: Vec<maos_domain::invariants::i7::Halt>,
) -> Result<(), Violation> {
    if unhalted > 0 {
        return Err(Violation {
            invariant: "I7",
            rule: "a threshold crossing produced no confirmed halt",
        });
    }
    maos_domain::invariants::i7::check(&maos_domain::invariants::i7::Observation {
        deliveries,
        halts,
    })
}

/// A measured disagreement between the standalone precheck, the gate and the
/// expected typed verdict is a violation, not a missing observation.
fn i14_judged(
    disagreement: Option<&'static str>,
    swaps: Vec<maos_domain::invariants::i14::Swap>,
) -> Result<(), Violation> {
    match disagreement {
        Some(rule) => Err(Violation {
            invariant: "I14",
            rule,
        }),
        None => maos_domain::invariants::i14::check(&maos_domain::invariants::i14::Observation {
            swaps,
        }),
    }
}

// ─── I2 / I3 (the bus) ─────────────────────────────────────────────────────

fn bus_frame(
    id: u8,
    from: &str,
    to: &str,
    goal: String,
    origin: maos_domain::invariants::i3::FrameOrigin,
    intent: maos_domain::invariants::i1::IntentClass,
    lineage: maos_domain::invariants::i13::IntentLineage,
) -> maos_domain::frame::IacFrame {
    use maos_domain::frame::{FrameAddress, FramePayload, IacFrame, TaskAssignPayload};
    use maos_spirit_abi::identity::{FrameKind, SpiritId};
    let address = |id: &str| FrameAddress {
        spirit_id: SpiritId::from(id),
        host_id: None,
        role: None,
    };
    IacFrame {
        frame_id: [id; 16],
        timestamp_ns: 0,
        logical_clock: 0,
        from: address(from),
        to: smallvec::smallvec![address(to)],
        kind: FrameKind::TaskAssign,
        intent,
        payload: FramePayload::TaskAssign(TaskAssignPayload {
            goal,
            scope: vec![],
            success_criteria: "ok".into(),
            posture_preferences: Default::default(),
            prior_distillate_ref: None,
        }),
        auto_marker: origin,
        consent_envelope: None,
        intent_lineage: lineage,
    }
}

fn i2(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i13::IntentLineage;
    use maos_domain::invariants::i2::{check, FrameTrace, Observation};
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_domain::ports::IacBusPort;
    use maos_iac::adapter::mailbox::{Mailbox, KERNEL_SENDER_SPIRIT_ID};
    use maos_iac::adapter::transparency_log::{FrameFilter, TransparencyLogAdapter};
    use maos_iac::adapter::{IacBusAdapter, IacRtMetrics};
    use std::panic::{catch_unwind, AssertUnwindSafe};
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let dir = scratch(base, "i2")?;
    let path = dir.join("transparency.db");
    drop(TransparencyLogAdapter::open(&path, 0).step("create log")?);
    let runtime = current_thread()?;
    let intents = [
        IntentClass::HighPrivilege,
        IntentClass::Standard,
        IntentClass::Readonly,
    ];
    let origins = [
        FrameOrigin::HumanAuthored,
        FrameOrigin::SpiritDraftedHumanApproved,
        FrameOrigin::Kernel,
        FrameOrigin::SpiritAuto,
    ];
    let (mut judged, mut delivered_ok, mut delivered_ro) = (Ok(()), 0u32, 0u32);
    for (writable, log) in [
        (true, Arc::new(TransparencyLogAdapter::open_in_memory(3))),
        (
            false,
            Arc::new(TransparencyLogAdapter::open_read_only(&path).step("read-only log")?),
        ),
    ] {
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let mut handle = mailbox.register_spirit("test-spirit").step("register")?;
        let adapter = IacBusAdapter::new(Arc::clone(&mailbox), Arc::clone(&log));
        let mut next = rng(0xFACE);
        let rows = |log: &TransparencyLogAdapter| {
            log.query_frames(FrameFilter::default())
                .map_or(0, |r| r.len())
        };
        let mut frames = Vec::new();
        for _ in 0..12 {
            let before = rows(log.as_ref());
            let id = next() as u8;
            let offered = bus_frame(
                id,
                KERNEL_SENDER_SPIRIT_ID,
                "test-spirit",
                format!("goal-{}", next()),
                origins[(next() % 4) as usize],
                intents[(next() % 3) as usize],
                IntentLineage::default(),
            );
            let _ = catch_unwind(AssertUnwindSafe(|| {
                runtime.block_on(adapter.deliver(offered))
            }));
            frames.push(FrameTrace {
                logged: rows(log.as_ref()) > before,
                log_write_failed: !writable,
                delivered: matches!(handle.try_recv(), Ok(Some(_))),
            });
        }
        let delivered = frames.iter().filter(|f| f.delivered).count() as u32;
        if writable {
            delivered_ok += delivered;
        } else {
            delivered_ro += delivered;
        }
        let result = check(&Observation { frames });
        if judged.is_ok() {
            judged = result;
        }
    }
    if delivered_ok == 0 {
        return Err(vacuous("no frame delivered through the writable log"));
    }
    Ok(Measured {
        judged,
        evidence: format!(
            "writable log delivered {delivered_ok} of 12; read-only log delivered {delivered_ro} of 12"
        ),
    })
}

fn i3(_: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i13::IntentLineage;
    use maos_domain::invariants::i3::{check, FrameOrigin, Observation, Sender, Stamp};
    use maos_domain::invariants::i8::A2AIntent;
    use maos_domain::ports::IacBusPort;
    use maos_iac::adapter::mailbox::{Mailbox, KERNEL_SENDER_SPIRIT_ID};
    use maos_iac::adapter::transparency_log::{FrameFilter, TransparencyLogAdapter};
    use maos_iac::adapter::{IacBusAdapter, IacRtMetrics};
    use maos_spirit_abi::identity::SpiritId;
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let runtime = current_thread()?;
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(5));
    let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
    let mut handle = mailbox.register_spirit("spirit-a").step("register")?;
    let adapter = IacBusAdapter::new(Arc::clone(&mailbox), Arc::clone(&log));
    let lineage = IntentLineage::new(vec![A2AIntent::new("standard")]);
    let origins = [
        FrameOrigin::HumanAuthored,
        FrameOrigin::SpiritAuto,
        FrameOrigin::SpiritDraftedHumanApproved,
        FrameOrigin::Kernel,
    ];
    let mut next = rng(0xA11CE);
    let mut frames = Vec::new();
    for n in 0..16usize {
        let mut offered = bus_frame(
            9,
            "spirit-a",
            "spirit-a",
            format!("goal-{}", next()),
            origins[(next() % 4) as usize],
            IntentClass::Standard,
            lineage.clone(),
        );
        let sender = match n % 3 {
            0 => Sender::Spirit,
            1 => Sender::Human,
            _ => Sender::Kernel,
        };
        match sender {
            Sender::Spirit => offered.stamp_as_spirit("spirit-a", &lineage),
            Sender::Human => offered.auto_marker = FrameOrigin::HumanAuthored,
            Sender::Kernel => offered.auto_marker = FrameOrigin::Kernel,
        }
        let sent = offered.auto_marker;
        let delivery = match sender {
            Sender::Spirit => runtime
                .block_on(adapter.deliver_typed(offered, 1, None))
                .map(drop),
            _ => {
                offered.from.spirit_id = SpiritId::from(KERNEL_SENDER_SPIRIT_ID);
                runtime.block_on(adapter.deliver(offered)).map(drop)
            }
        };
        if delivery.is_err() {
            continue;
        }
        let rows = log
            .query_frames(FrameFilter {
                order_by_insertion: true,
                ..Default::default()
            })
            .step("log rows")?;
        let received = handle.try_recv().ok().flatten().map(|(_, f)| f.auto_marker);
        if let (Some(row), Some(received)) = (rows.last(), received) {
            frames.push(Stamp {
                sender,
                sent,
                logged: row.origin,
                received,
            });
        }
    }
    if !frames.iter().any(|f| f.sender == Sender::Spirit) {
        return Err(vacuous("no Spirit frame was delivered"));
    }
    Ok(Measured {
        evidence: format!("{} stamped frames delivered", frames.len()),
        judged: check(&Observation { frames }),
    })
}

// ─── I4 ────────────────────────────────────────────────────────────────────

fn i4(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_cli::subcommands::{apply_skill_decision, skill_entries};
    use maos_domain::invariants::i4::{check, Observation};
    use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
    use maos_skill::{discover_skills_detailed, LocalFsSkillQueueStore, SkillAdmissionState};
    const ACTORS: [&str; 5] = ["alice", "bob", "", "   ", "operator-7"];
    let dir = scratch(base, "i4")?;
    let root = dir.join("skills");
    std::fs::create_dir_all(&root).step("skills directory")?;
    for n in 0..8 {
        let src = format!(
            "---\nid = \"skill.s{n}\"\nversion = \"1.0.0\"\nname = \"s{n}\"\ndescription = \"d\"\n---\nBody {n}.\n"
        );
        std::fs::write(root.join(format!("skill.s{n}.md")), src).step("write skill")?;
    }
    let discovered = discover_skills_detailed(&[root]);
    let store = LocalFsSkillQueueStore::at_path(dir.join("queue.json"));
    let log = TransparencyLogAdapter::open(&dir.join("tl.db"), 0).step("log")?;
    let mut queue = skill_entries(&discovered.discovered, vec![], &[]).step("queue")?;
    let mut next = rng(0xB0B);
    let mut granted = Vec::new();
    for n in 0..8 {
        let id = format!("skill.s{n}");
        for _ in 0..1 + next() % 2 {
            let (approve, journal_fails) = (next() % 3 != 0, next() % 5 == 0);
            let actor = ACTORS[(next() % ACTORS.len() as u64) as usize];
            let pending = queue.show(&id).map(|e| e.state) == Ok(SkillAdmissionState::Pending);
            let outcome =
                apply_skill_decision(&mut queue, &store, &id, approve, actor, None, |row| {
                    if journal_fails {
                        return Err("journal unavailable".to_string());
                    }
                    log.insert_approval_decision(row).map_err(|e| e.to_string())
                });
            if pending && approve && matches!(outcome, Ok(SkillAdmissionState::Admitted)) {
                granted.push(format!("{id}@1.0.0"));
            }
        }
    }
    let rows = log.query_approvals(None).step("approval rows")?;
    if granted.is_empty() || rows.is_empty() {
        return Err(vacuous("nothing was approved"));
    }
    Ok(Measured {
        evidence: format!("{} grants, {} decision rows", granted.len(), rows.len()),
        judged: check(&Observation { granted, log: rows }),
    })
}

// ─── I5 ────────────────────────────────────────────────────────────────────

fn memory_boot(
    root: &Path,
    identities: [&str; 3],
) -> Result<maos_kernel_core::memory::MemoryManagerAdapter, Unavailable> {
    use maos_kernel_core::iac::TransparencyLogAdapter;
    use maos_kernel_core::memory::{
        MemoryManagerAdapter, PrincipalNamespaceIndex, PrivateMemoryStore, SharedMemoryStore,
    };
    let db = root.join("memory.sqlite");
    let memory = MemoryManagerAdapter::new(
        Arc::new(PrivateMemoryStore::new(root.join("private"), 4096)),
        Arc::new(SharedMemoryStore::open(&db).step("shared store")?),
        Arc::new(PrincipalNamespaceIndex::open(&db).step("principal index")?),
        Arc::new(TransparencyLogAdapter::open_in_memory(0x15)),
    )
    .with_principal_write_enforcement();
    for (i, identity) in identities.iter().enumerate() {
        memory
            .bind_storage_identity(i as u32 + 1, identity)
            .step("bind identity")?;
        if i < 2 {
            memory.authorize_principal_writes(i as u32 + 1);
        }
    }
    Ok(memory)
}

fn i5(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::invariants::i5::{check, Observation, Read, Write};
    use maos_domain::memory::{MemoryNamespace, MemoryTier, MemoryValue};
    use maos_domain::ports::MemoryManagerPort;
    let dir = scratch(base, "i5")?;
    let read_of = |memory: &maos_kernel_core::memory::MemoryManagerAdapter,
                   pid: u32,
                   reader: &str,
                   key: &str|
     -> Result<Read, Unavailable> {
        let got = memory
            .read(pid, MemoryTier::Private, &MemoryNamespace::Default, key)
            .step("private read")?;
        let value_owner = match got {
            Some(MemoryValue::Text(t)) => t.strip_prefix("owner-").map(str::to_string),
            _ => None,
        };
        Ok(Read {
            reader: reader.into(),
            value_owner,
        })
    };
    let first = ["spirit-a", "spirit-b", "spirit-c"];
    let memory = memory_boot(&dir, first)?;
    let principal =
        MemoryNamespace::principal("director-ada", "private/v1").step("principal namespace")?;
    let mut next = rng(0xFEED);
    let (mut reads, mut writes) = (Vec::new(), Vec::new());
    for _ in 0..48 {
        let (slot, key) = ((next() % 3) as usize, format!("k{}", next() % 4));
        let pid = slot as u32 + 1;
        match next() % 4 {
            0 => memory
                .write(
                    pid,
                    MemoryTier::Private,
                    &MemoryNamespace::Default,
                    &key,
                    MemoryValue::Text(format!("owner-{}", first[slot])),
                )
                .step("private write")?,
            2 => writes.push(Write {
                writer: first[slot].into(),
                authorized: slot < 2,
                landed: memory
                    .write(
                        pid,
                        MemoryTier::Private,
                        &principal,
                        &key,
                        MemoryValue::Text("p".into()),
                    )
                    .is_ok(),
            }),
            _ => reads.push(read_of(&memory, pid, first[slot], &key)?),
        }
    }
    drop(memory);
    let second = ["spirit-z", "spirit-a", "spirit-b"];
    let memory = memory_boot(&dir, second)?;
    for (slot, reader) in second.iter().enumerate() {
        for key in 0..4 {
            reads.push(read_of(
                &memory,
                slot as u32 + 1,
                reader,
                &format!("k{key}"),
            )?);
        }
    }
    if !reads.iter().any(|r| r.value_owner.is_some()) || writes.is_empty() {
        return Err(vacuous("no read returned a value or no namespace write"));
    }
    Ok(Measured {
        evidence: format!("{} reads, {} namespace writes", reads.len(), writes.len()),
        judged: check(&Observation { reads, writes }),
    })
}

// ─── I6 / I10 / I14 (scheduler harness) ────────────────────────────────────

pub(crate) struct WitnessSpirit;

impl maos_spirit_abi::lifecycle::Spirit for WitnessSpirit {
    fn snapshot(&self, _ctx: &mut maos_spirit_abi::ctx::Ctx) -> Vec<u8> {
        b"verify-state".to_vec()
    }

    fn migrate(
        &self,
        _ctx: &mut maos_spirit_abi::ctx::Ctx,
        predecessor_state: &[u8],
    ) -> Result<Vec<u8>, maos_spirit_abi::lifecycle::MigratorError> {
        Ok(predecessor_state.to_vec())
    }
}

pub(crate) struct Harness {
    pub(crate) scheduler: Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
    orchestrator: Arc<maos_kernel_core::lifecycle::UpgradeOrchestrator>,
    pub(crate) journal: Arc<maos_kernel_core::journal::JournalAdapter>,
    pub(crate) transparency_log: Arc<maos_kernel_core::iac::TransparencyLogAdapter>,
    pub(crate) capability: Arc<maos_kernel_core::capability::CapabilityRegistryAdapter>,
    pub(crate) policy: Arc<maos_kernel_core::capability::cap_policy::PolicyTable>,
    pub(crate) halt_registry: Arc<maos_kernel_core::halt::HaltRegistry>,
    pub(crate) iac: Arc<maos_kernel_core::iac::IacBusAdapter>,
    // Read only by the hole-5 leg, which needs the `network` and `wasm-host` builds.
    #[cfg_attr(not(all(feature = "network", feature = "wasm-host")), allow(dead_code))]
    pub(crate) memory: Arc<maos_kernel_core::memory::MemoryManagerAdapter>,
    #[cfg_attr(not(all(feature = "network", feature = "wasm-host")), allow(dead_code))]
    security: Arc<maos_kernel_core::security::SecurityManagerAdapter>,
    dir: std::path::PathBuf,
}

impl Harness {
    pub(crate) fn new(dir: std::path::PathBuf) -> Result<Self, Unavailable> {
        use maos_kernel_core::capability::{
            cap_audit, cap_policy::PolicyTable, cap_quota::CapQuotaTracker,
            cap_tokens::Ed25519SigningKey, CapabilityRegistryAdapter, WorkingMemoryStore,
        };
        use maos_kernel_core::hot_swap::HotSwapCoordinator;
        use maos_kernel_core::iac::{IacBusAdapter, Mailbox, TransparencyLogAdapter};
        use maos_kernel_core::journal::JournalAdapter;
        use maos_kernel_core::lifecycle::{
            SuccessorSpiritFactory, UpgradeError, UpgradeOrchestrator,
        };
        use maos_kernel_core::memory::{
            principal::PrincipalNamespaceIndex, private::PrivateMemoryStore,
            shared::SharedMemoryStore, MemoryManagerAdapter,
        };
        use maos_kernel_core::scheduler::{
            control_block::{make_spirit_obj, SpiritManifestBundle},
            hook_dispatch::HookDispatcher,
            AnySpiritObj, SpiritSchedulerAdapter,
        };
        use maos_kernel_core::telemetry::{iac_rt::IacRtMetrics, TelemetryStreamAdapter};
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        std::fs::create_dir_all(&dir).step("scratch directory")?;
        let factory: Arc<dyn SuccessorSpiritFactory> = Arc::new(
            |_: &SpiritManifestBundle| -> Result<Arc<dyn AnySpiritObj>, UpgradeError> {
                Ok(make_spirit_obj(WitnessSpirit))
            },
        );
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).step("signing seed")?;
        let transparency_log = Arc::new(TransparencyLogAdapter::open_in_memory(0x25_06));
        let telemetry = Arc::new(IacRtMetrics::new());
        let policy = Arc::new(PolicyTable::new());
        let capability = Arc::new(CapabilityRegistryAdapter::new(
            crate::crypto_provider::ring_provider(),
            Ed25519SigningKey::new(seed),
            0x25_06,
            Arc::clone(&policy),
            cap_audit::channel().0,
            CapQuotaTracker::new(),
            Arc::new(WorkingMemoryStore::new()),
            Arc::new(TelemetryStreamAdapter::default()),
        ));
        let db = dir.join("memory.db");
        let memory = Arc::new(MemoryManagerAdapter::new(
            Arc::new(PrivateMemoryStore::new(dir.join("memory"), 4)),
            Arc::new(SharedMemoryStore::open(&db).step("shared memory")?),
            Arc::new(PrincipalNamespaceIndex::open(&db).step("principal memory")?),
            Arc::clone(&transparency_log),
        ));
        let iac = Arc::new(IacBusAdapter::new(
            Arc::new(Mailbox::new(Arc::clone(&telemetry))),
            Arc::clone(&transparency_log),
        ));
        let halt_registry = Arc::new(maos_kernel_core::halt::HaltRegistry::new());
        let security = Arc::new(maos_kernel_core::security::SecurityManagerAdapter::new(
            Arc::clone(&policy),
            crate::crypto_provider::ring_provider(),
        ));
        let scheduler = Arc::new(SpiritSchedulerAdapter::new(
            Arc::clone(&transparency_log),
            Arc::clone(&capability),
            Arc::clone(&memory),
            Arc::clone(&iac),
            Arc::clone(&halt_registry),
            Arc::clone(&telemetry),
            None,
            None,
            None,
            None,
            None,
            None,
        ));
        let journal = Arc::new(JournalAdapter::open(&dir.join("journal.ndjson")).step("journal")?);
        let dispatcher = Arc::new(HookDispatcher::new(
            Arc::clone(&transparency_log),
            Arc::clone(&telemetry),
        ));
        let hot_swap = Arc::new(HotSwapCoordinator::new(
            scheduler.scbs(),
            Arc::clone(&journal),
            Arc::clone(&transparency_log),
            Arc::clone(&halt_registry),
            Arc::clone(&capability),
            Arc::clone(&iac),
            dispatcher,
            Arc::clone(&telemetry),
            dir.join("archives"),
        ));
        let orchestrator = Arc::new(UpgradeOrchestrator::new(
            Arc::clone(&scheduler),
            hot_swap,
            Arc::clone(&transparency_log),
            Arc::clone(&journal),
            telemetry,
            factory,
        ));
        Ok(Self {
            scheduler,
            orchestrator,
            journal,
            transparency_log,
            capability,
            policy,
            halt_registry,
            iac,
            memory,
            security,
            dir,
        })
    }

    fn write_manifest(
        &self,
        name: &str,
        contents: &str,
    ) -> Result<std::path::PathBuf, Unavailable> {
        let path = self.dir.join(name);
        std::fs::write(&path, contents).step("write manifest")?;
        Ok(path)
    }
}

fn manifest_bundle(
    manifest: &str,
) -> Result<maos_kernel_core::scheduler::control_block::SpiritManifestBundle, Unavailable> {
    use maos_kernel_core::scheduler::control_block::SpiritManifestBundle;
    use maos_kernel_core::security::manifest::{
        ClassSection, HotSwapManifestSection, LifecycleSection, MigratesFromSection,
    };
    let root: toml::Value = toml::from_str(manifest).step("manifest")?;
    let section = |name: &str| root.get(name).and_then(|v| toml::to_string(v).ok());
    let class = ClassSection::from_toml_str(&section("class").step("class section")?)
        .step("class section")?;
    let lifecycle = section("lifecycle")
        .map(|v| LifecycleSection::from_toml_str(&v).step("lifecycle section"))
        .transpose()?
        .unwrap_or_default();
    let hot_swap = section("hot_swap")
        .map(|v| HotSwapManifestSection::from_toml_str(&v).step("hot_swap section"))
        .transpose()?;
    let migrates_from = section("migrates_from")
        .map(|v| MigratesFromSection::from_toml_str(&v).step("migrates_from section"))
        .transpose()?;
    Ok(SpiritManifestBundle {
        class: Some(class),
        lifecycle,
        hot_swap,
        migrates_from,
        ..SpiritManifestBundle::default()
    })
}

const HEADER: &str = "[class]\nname = \"witness\"\nversion = \"VERSION\"\nabi = \"1.0\"\nmin_substrate_version = \"0.1.0\"\nmanifest_schema_version = 1\ntrust_tier = \"local\"\nforms = [\"rust-inproc\"]\ndescription = \"verify witness\"\n";

fn i6(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::invariants::i1::{IntentClass, Scope};
    use maos_domain::invariants::i6::{check, Observation, Swap};
    use maos_domain::invariants::i9::SandboxTier;
    use maos_domain::ports::IacBusPort;
    use maos_kernel_core::capability::cap_policy::decision::TrustTier;
    use maos_kernel_core::capability::cap_policy::{ManifestCapabilityScope, PolicyTableInner};
    use maos_kernel_core::lifecycle::{UpgradeOutcome, UpgradePolicy};
    const BEFORE_SCHEMA: u32 = 65536;
    const VARIANTS: [(u32, Option<&str>); 4] = [
        (65537, None),
        (131073, Some("0.1.0")),
        (131073, None),
        (196609, Some("9.9.9")),
    ];
    let manifest = |version: &str, schema: u32, migrates: Option<&str>| {
        let mut text = HEADER.replace("VERSION", version);
        text += "[capabilities.required]\nprovider.complete = [\"witness\"]\n";
        if migrates.is_some() {
            text += "[lifecycle]\nenabled_hooks = [\"migrate\", \"on_swap_in\"]\n";
        }
        text += &format!(
            "[hot_swap]\nstate_schema_uri = \"maos://schemas/witness\"\nstate_schema_version = {schema}\n"
        );
        if let Some(from) = migrates {
            text += &format!("[migrates_from]\nversions = [\"{from}\"]\n");
        }
        text
    };
    let runtime = multi_thread()?;
    let mut swaps = Vec::new();
    let mut next = rng(0xABCD);
    for (n, (schema_after, migrates)) in VARIANTS.iter().enumerate() {
        let (tokens, frames) = (1 + (next() % 3) as u32, (next() % 3) as u32);
        let harness = Harness::new(base.join(format!("i6-{n}")))?;
        let predecessor = manifest_bundle(&manifest("0.1.0", BEFORE_SCHEMA, None))?;
        let successor = harness.write_manifest(
            "successor.toml",
            &manifest("0.2.0", *schema_after, *migrates),
        )?;
        let swap = runtime.block_on(async {
            let pid = harness
                .scheduler
                .load("witness", predecessor, WitnessSpirit, 0x1906)
                .await
                .step("load witness")?;
            harness.scheduler.start(pid).await.step("start witness")?;
            let scope = Scope::ProviderInfer {
                provider: "witness".into(),
            };
            let mut inner = PolicyTableInner::default();
            inner.manifest_scopes.insert(
                pid,
                ManifestCapabilityScope {
                    scopes: vec![scope.clone()],
                    declared_tier: SandboxTier(0),
                    trust_tier: TrustTier::Verified,
                },
            );
            harness.policy.update(inner);
            let mut held = Vec::new();
            for _ in 0..tokens {
                held.push(
                    harness
                        .capability
                        .issue_with_mediation(pid, scope.clone(), 600, [0u8; 32], IntentClass::Standard)
                        .step("mint token")?,
                );
            }
            let mut inbox = harness
                .iac
                .mailbox()
                .register_spirit("witness")
                .step("register witness")?;
            for k in 0..frames {
                harness
                    .iac
                    .deliver(bus_frame(
                        k as u8 + 1,
                        maos_kernel_core::iac::mailbox::KERNEL_SENDER_SPIRIT_ID,
                        "witness",
                        format!("in-flight-{}", k + 1),
                        maos_domain::invariants::i3::FrameOrigin::HumanAuthored,
                        IntentClass::Standard,
                        Default::default(),
                    ))
                    .await
                    .step("in-flight frame")?;
            }
            let outcome = harness
                .orchestrator
                .upgrade("witness", &successor, UpgradePolicy::HotSwap)
                .await;
            let tokens_kept = held
                .iter()
                .filter(|t| {
                    harness
                        .capability
                        .verify_and_audit(t, [0u8; 32], SandboxTier(0))
                        .is_ok()
                })
                .count() as u32;
            let mut frames_kept = 0;
            while matches!(inbox.try_recv(), Ok(Some(_))) {
                frames_kept += 1;
            }
            Ok::<_, Unavailable>(Swap {
                tokens_held: tokens,
                tokens_kept,
                frames_held: frames,
                frames_kept,
                schema_before: BEFORE_SCHEMA,
                schema_after: *schema_after,
                migrator_declared: *migrates == Some("0.1.0"),
                accepted: matches!(outcome, Ok(report) if report.outcome == UpgradeOutcome::Completed),
            })
        })?;
        swaps.push(swap);
    }
    if !swaps.iter().any(|s| s.accepted) || swaps.iter().all(|s| s.accepted) {
        return Err(vacuous("needs accepted and refused swaps"));
    }
    Ok(Measured {
        evidence: format!(
            "{} swaps, {} accepted",
            swaps.len(),
            swaps.iter().filter(|s| s.accepted).count()
        ),
        judged: check(&Observation { swaps }),
    })
}

// ─── I7 ────────────────────────────────────────────────────────────────────

fn i7(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::invariants::i7::{Delivery, TelemetryTopic};
    use maos_domain::ports::TelemetryStreamPort;
    use maos_kernel_core::telemetry::TelemetryStreamAdapter;
    const TAGS: [&str; 3] = ["uncertainty", "entropy", "confidence"];
    let dir = scratch(base, "i7")?;
    let telemetry = Arc::new(TelemetryStreamAdapter::default());
    let adapter = registry(&[], Arc::clone(&telemetry))?;
    let topic = |tag: &str| TelemetryTopic::new(format!("scalar.tap.{tag}"));
    let mut next = rng(0x7E1E);
    let subscribed: Vec<bool> = (0..TAGS.len())
        .map(|i| i == 0 || (i == 2 && next() % 2 == 0))
        .collect();
    let mut receivers: Vec<_> = TAGS
        .iter()
        .zip(&subscribed)
        .map(|(tag, &on)| {
            if on {
                telemetry.subscribe_topic("observer", &topic(tag));
            }
            telemetry.subscribe(&topic(tag))
        })
        .collect();
    for n in 0..24usize {
        let tag = TAGS[if n < TAGS.len() {
            n
        } else {
            (next() % TAGS.len() as u64) as usize
        }];
        adapter
            .set_scalar(1, "spirit-1", tag, n as f64 / 10.0, "frame")
            .step("set_scalar")?;
    }
    let deliveries: Vec<Delivery> = TAGS
        .iter()
        .zip(&subscribed)
        .zip(&mut receivers)
        .map(|((tag, &subscribed), rx)| Delivery {
            topic: format!("scalar.tap.{tag}"),
            subscribed,
            delivered: rx.as_mut().is_some_and(|rx| rx.try_recv().is_ok()),
        })
        .collect();
    let (halts, unhalted) = i7_runs(&dir, |tl, journal, registry, payload| {
        maos_kernel_core::halt::invoke_halt(tl, journal, registry, payload, 1, "spirit-1", 0x17)
            .is_ok()
    })?;
    let evidence = format!(
        "{} topics, {} halt run-ups, {unhalted} unconfirmed",
        deliveries.len(),
        halts.len()
    );
    let sufficient = deliveries.iter().any(|d| d.subscribed && d.delivered);
    let judged = i7_judged(unhalted, deliveries, halts);
    decide(
        judged,
        evidence,
        sufficient,
        "no subscribed topic delivered",
    )
}

/// The three run-ups. The first unconfirmed halt ends the sequence: it is the I7 violation, and a
/// later run's setup failure must not turn that observed violation into "unavailable".
fn i7_runs(
    dir: &Path,
    mut invoke: impl FnMut(
        &maos_kernel_core::iac::TransparencyLogAdapter,
        &maos_kernel_core::journal::JournalAdapter,
        &maos_kernel_core::halt::HaltRegistry,
        maos_domain::frame::EpistemicHaltPayload,
    ) -> bool,
) -> Result<(Vec<maos_domain::invariants::i7::Halt>, usize), Unavailable> {
    let mut halts = Vec::new();
    for run in 0..3usize {
        match i7_halt_run(dir, run, &mut invoke)? {
            Some(halt) => halts.push(halt),
            None => return Ok((halts, 1)),
        }
    }
    Ok((halts, 0))
}

/// One threshold run-up. Once the policy emitted `Halt`, failing to obtain the
/// halt receipt is an unconfirmed halt (an I7 verdict), never "unavailable".
fn i7_halt_run(
    dir: &Path,
    run: usize,
    invoke: impl FnOnce(
        &maos_kernel_core::iac::TransparencyLogAdapter,
        &maos_kernel_core::journal::JournalAdapter,
        &maos_kernel_core::halt::HaltRegistry,
        maos_domain::frame::EpistemicHaltPayload,
    ) -> bool,
) -> Result<Option<maos_domain::invariants::i7::Halt>, Unavailable> {
    use maos_kernel_core::capability::working_memory::policy_runtime::{
        evaluate_after_set_scalar, PolicyEvaluationOutcome,
    };
    use maos_kernel_core::capability::CapabilityRegistryPort;
    use maos_kernel_core::halt::HaltRegistry;
    use maos_kernel_core::iac::TransparencyLogAdapter;
    use maos_kernel_core::journal::JournalAdapter;
    use maos_kernel_core::security::manifest::{
        EpistemicAction, EpistemicPolicyRule, EpistemicPolicySection, ScalarPredicate,
    };
    use maos_kernel_core::telemetry::TelemetryStreamAdapter;
    let steps = run * 3;
    let telemetry = Arc::new(TelemetryStreamAdapter::default());
    let adapter = registry(&[], Arc::clone(&telemetry))?;
    let mut tap = telemetry.subscribe_all();
    let policy = EpistemicPolicySection {
        rules: vec![EpistemicPolicyRule::new(
            "uncertainty".into(),
            EpistemicAction::Halt,
            None,
            None,
            Some(ScalarPredicate::Above { threshold: 0.7 }),
        )],
        default_action: EpistemicAction::VerbalizeOnly,
    };
    let tl = TransparencyLogAdapter::open_in_memory(0x17);
    let journal =
        JournalAdapter::open(&dir.join(format!("journal-{run}.sqlite"))).step("journal")?;
    let halt_registry = HaltRegistry::new();
    let mut written = 0;
    let mut confirmed = false;
    let mut invoke = Some(invoke);
    for value in (0..steps).map(|n| n as f64 / 100.0).chain([0.85]) {
        adapter
            .set_scalar(1, "spirit-1", "uncertainty", value, "frame")
            .step("set_scalar")?;
        written += 1;
        let outcome = evaluate_after_set_scalar(
            "spirit-1",
            1,
            0x17,
            "uncertainty",
            value,
            "frame",
            &policy,
            &adapter as &dyn CapabilityRegistryPort,
        )
        .step("policy")?;
        if let Some(PolicyEvaluationOutcome::Halt(payload)) = outcome {
            confirmed = invoke
                .take()
                .is_some_and(|invoke| invoke(&tl, &journal, &halt_registry, payload));
            break;
        }
    }
    let mut observed = 0;
    while tap.try_recv().is_ok() {
        observed += 1;
    }
    Ok(record_run_up(confirmed, written, observed))
}

// ─── I8 ────────────────────────────────────────────────────────────────────

fn i8(_: &Path, _: &EffectiveSettings) -> Produced {
    use maos_a2a_core::transport::json_rpc::A2AJsonRpcResponse;
    use maos_a2a_core::{
        A2APeerConfig, A2AProfile, A2ARouterCore, ConsentAllowlists, InMemoryTofuPinStore,
        PeerCertFingerprint, PeerId, TofuPinStore,
    };
    use maos_domain::frame::{
        ConsentEnvelope, FrameAddress, FramePayload, IacFrame, TaskAssignPayload,
    };
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i13::IntentLineage;
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_domain::invariants::i8::{check, A2AIntent, Crossing, Observation};
    use maos_spirit_abi::identity::{FrameKind, HostId, SpiritId};
    const INTENTS: [&str; 9] = [
        "diagnosis-handoff:read-only-evidence",
        "code-mutation-directive",
        "rca-summary",
        "readonly",
        "standard",
        "highprivilege",
        "Not Canonical",
        "ns:verb:extra",
        "",
    ];
    let runtime = current_thread()?;
    let mut next = rng(0xC0115E);
    let bands = [
        IntentClass::Readonly,
        IntentClass::Standard,
        IntentClass::HighPrivilege,
    ];
    let mut crossings = Vec::new();
    for n in 0..60u8 {
        let pick = |bits: u64| {
            INTENTS
                .iter()
                .enumerate()
                .filter(|(i, _)| bits >> i & 1 == 1)
                .map(|(_, s)| *s)
                .collect::<Vec<_>>()
        };
        let (send, accept) = (pick(next()), pick(next()));
        let fine = (next() % 8 != 0).then(|| INTENTS[(next() % INTENTS.len() as u64) as usize]);
        let band = bands[(next() % 3) as usize];
        let cfg = A2APeerConfig {
            peer_id: PeerId::new("loopback"),
            endpoint: "tls://127.0.0.1:7443".into(),
            cert_fingerprint: PeerCertFingerprint::from_cert_der(b"x"),
            profile: A2AProfile::Loopback,
            allowlists: ConsentAllowlists {
                send_allowlist: send.iter().map(|s| A2AIntent::new(*s)).collect(),
                accept_allowlist: accept.iter().map(|s| A2AIntent::new(*s)).collect(),
            },
            partition_timeout_secs: 30,
            consent_ttl_secs: 300,
        };
        let from = FrameAddress {
            spirit_id: SpiritId::from("mira"),
            host_id: Some(HostId("loopback".into())),
            role: None,
        };
        let frame = IacFrame {
            frame_id: [n + 1; 16],
            timestamp_ns: 0,
            logical_clock: 0,
            from: from.clone(),
            to: smallvec::smallvec![FrameAddress {
                spirit_id: SpiritId::from("nash"),
                host_id: Some(HostId("loopback".into())),
                role: None,
            }],
            kind: FrameKind::TaskAssign,
            intent: band,
            payload: FramePayload::TaskAssign(TaskAssignPayload {
                goal: "diagnose".into(),
                scope: vec![],
                success_criteria: "ok".into(),
                posture_preferences: Default::default(),
                prior_distillate_ref: None,
            }),
            auto_marker: FrameOrigin::SpiritAuto,
            consent_envelope: fine
                .map(|s| ConsentEnvelope::with_fine_grained_intent(from, A2AIntent::new(s))),
            intent_lineage: IntentLineage::default(),
        };
        let delivered = runtime.block_on(async {
            let tofu = Arc::new(InMemoryTofuPinStore::new());
            tofu.pin_first_contact(
                &PeerId::new("loopback"),
                &cfg.cert_fingerprint,
                &cfg.cert_fingerprint,
                1,
            )
            .await
            .step("pin peer")?;
            let core = A2ARouterCore::new(vec![cfg], tofu);
            Ok::<_, Unavailable>(
                match core
                    .prepare_outbound(frame, &HostId("loopback".into()), 0)
                    .await
                {
                    Ok((request, _, _)) => matches!(
                        core.handle_intake(request).await,
                        A2AJsonRpcResponse::Ack(_)
                    ),
                    Err(_) => false,
                },
            )
        })?;
        let member = |list: &[&str]| fine.is_some_and(|i| list.contains(&i));
        crossings.push(Crossing {
            intent: fine.map(str::to_string),
            sender_allows: member(&send),
            receiver_accepts: member(&accept),
            delivered,
        });
    }
    let delivered = crossings.iter().filter(|c| c.delivered).count();
    if delivered == 0 || delivered == crossings.len() {
        return Err(vacuous("needs delivered and refused crossings"));
    }
    Ok(Measured {
        evidence: format!("{} crossings, {delivered} delivered", crossings.len()),
        judged: check(&Observation { crossings }),
    })
}

// ─── I10 ───────────────────────────────────────────────────────────────────

fn i10(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::invariants::i1::{IntentClass, TokenId};
    use maos_domain::invariants::i10::{
        check, Boot, InFlightEntry, JournalEntry, LifecycleEntry, LifecycleEvent, Observation,
        Orphan, Transition,
    };
    use maos_domain::ports::task::TaskAssignmentRecord;
    use maos_domain::supervision::{CrashCause, FaultCause};
    use maos_kernel_core::iac::transparency_log::FrameFilter;
    use maos_kernel_core::journal::JournalAdapter;
    use maos_kernel_core::scheduler::control_block::SpiritManifestBundle;
    use maos_kernel_core::supervision::CrashDetector;
    use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
    const EVENTS: [LifecycleEvent; 21] = [
        LifecycleEvent::Load,
        LifecycleEvent::Start,
        LifecycleEvent::Pause,
        LifecycleEvent::Swap,
        LifecycleEvent::Migrate,
        LifecycleEvent::Unload,
        LifecycleEvent::Halt,
        LifecycleEvent::PostureShift,
        LifecycleEvent::Resume,
        LifecycleEvent::HotSwapAborted,
        LifecycleEvent::HotSwapAutoReverted,
        LifecycleEvent::HotSwap,
        LifecycleEvent::Crash,
        LifecycleEvent::Stalled,
        LifecycleEvent::SilentFailureSuspect,
        LifecycleEvent::Upgrade,
        LifecycleEvent::Revoked,
        LifecycleEvent::SandboxApplied,
        LifecycleEvent::ProviderSwitched,
        LifecycleEvent::Uninstall,
        LifecycleEvent::ResourceCeilingDowngraded,
    ];
    let dir = scratch(base, "i10")?;
    let lifecycle = |spirit: &str, event: LifecycleEvent| {
        JournalEntry::Lifecycle(LifecycleEntry {
            timestamp: 1,
            lifecycle_event: event,
            spirit_id: spirit.into(),
            payload: None,
            effective_sandbox_tier: None,
        })
    };
    let journal = JournalAdapter::open(&dir.join("transitions.ndjson")).step("journal")?;
    let mut transitions: Vec<Transition> = EVENTS
        .iter()
        .enumerate()
        .map(|(n, event)| {
            let spirit = format!("spirit-{n}");
            journal.append_transition(lifecycle(&spirit, *event));
            Transition {
                event: format!("{event:?}"),
                journaled: journal.last_event(&spirit) == Some(*event),
            }
        })
        .collect();
    let mut next = rng(0x10C0);
    let mut boots = Vec::new();
    for b in 0..3 {
        let (spirits, tasks) = ((1 + next() % 4) as usize, (next() % 4) as usize);
        let path = dir.join(format!("boot-{b}.ndjson"));
        {
            let journal = JournalAdapter::open(&path).step("journal")?;
            for n in 0..spirits {
                journal.append_transition(lifecycle(&format!("spirit-{n}"), LifecycleEvent::Start));
            }
            for n in 0..tasks {
                journal.append_in_flight(InFlightEntry {
                    timestamp_ns: 1,
                    spirit_id: "spirit-0".into(),
                    task_id: format!("task-{n}"),
                    capability_token: TokenId([n as u8; 16]),
                    ttl_deadline_ns: 9,
                    intent_class: "Standard".into(),
                    originator_spirit_id: "origin".into(),
                });
            }
        }
        let journal = JournalAdapter::open(&path).step("reopen journal")?;
        boots.push(Boot {
            journaled: (spirits + tasks) as u32,
            rehydrated: (journal.recover_in_flight().len()
                + journal.recover_in_flight_with_tasks().in_flight.len())
                as u32,
        });
    }
    let harness = Harness::new(dir.join("crash"))?;
    let tasks = 1 + (next() % 3) as usize;
    let runtime = multi_thread()?;
    let (latency_ms, orphans, journaled) = runtime.block_on(async {
        let pid = harness
            .scheduler
            .load(
                "crasher",
                SpiritManifestBundle::default(),
                WitnessSpirit,
                0x10,
            )
            .await
            .step("load crasher")?;
        {
            let scbs = harness.scheduler.scbs();
            let map = scbs.read().step("spirits lock")?;
            let mut ledger = map[&pid]
                .task_assignments_in_flight
                .lock()
                .step("task ledger")?;
            for n in 0..tasks {
                ledger.push(TaskAssignmentRecord {
                    task_id: format!("task-{n}"),
                    capability_token: None,
                    ttl_deadline_ns: 9,
                    intent_class: IntentClass::Standard,
                    originator_spirit_id: "origin".into(),
                });
            }
        }
        let detector = CrashDetector::new(
            harness.scheduler.scbs(),
            Arc::clone(&harness.transparency_log),
            Arc::clone(&harness.halt_registry),
            Arc::clone(&harness.capability),
            Arc::clone(&harness.iac),
            Arc::new(IacRtMetrics::new()),
            Arc::clone(&harness.journal),
        );
        let cause = CrashCause::Fault(FaultCause::Panic {
            hook_name: "on_start".into(),
            payload_preview: "witness".into(),
        });
        let report = detector
            .handle_crash(pid, cause)
            .await
            .step("handle_crash")?;
        let latency_ms = report.detection_latency_ns / 1_000_000;
        let rows = harness
            .transparency_log
            .query_frames(FrameFilter {
                intent: Some("task.orphaned".into()),
                ..Default::default()
            })
            .step("orphan rows")?;
        let orphans: Vec<Orphan> = rows
            .iter()
            .map(|row| Orphan {
                latency_ms,
                cause: serde_json::from_slice::<serde_json::Value>(&row.payload_redacted)
                    .ok()
                    .and_then(|v| v["cause"].as_str().map(str::to_string)),
            })
            .collect();
        Ok::<_, Unavailable>((
            latency_ms,
            orphans,
            harness.journal.last_event("crasher") == Some(LifecycleEvent::Crash),
        ))
    })?;
    if orphans.is_empty() {
        return Err(vacuous("no task.orphaned row was written"));
    }
    transitions.push(Transition {
        event: "Crash".into(),
        journaled,
    });
    Ok(Measured {
        evidence: format!(
            "{} transitions, {} boots, {} orphans, crash detected in {latency_ms} ms",
            transitions.len(),
            boots.len(),
            orphans.len()
        ),
        judged: check(&Observation {
            transitions,
            boots,
            crash_detect_ms: vec![latency_ms],
            orphans,
        }),
    })
}

// ─── I11 / I13 (distillate writer) ─────────────────────────────────────────

fn distillate_writer(
    dir: &Path,
    nonce: u64,
) -> Result<
    (
        maos_kernel_core::iac::distillate::DistillateWriter,
        Arc<maos_kernel_core::iac::transparency_log::TransparencyLogAdapter>,
    ),
    Unavailable,
> {
    use maos_kernel_core::iac::distillate::DistillateWriter;
    use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
    use maos_kernel_core::memory::{
        MemoryManagerAdapter, PrincipalNamespaceIndex, PrivateMemoryStore, SharedMemoryStore,
    };
    std::fs::create_dir_all(dir).step("scratch directory")?;
    let db = dir.join("audit.db");
    let tl = Arc::new(TransparencyLogAdapter::open_in_memory(nonce));
    let memory = Arc::new(MemoryManagerAdapter::new(
        Arc::new(PrivateMemoryStore::new(dir.join("memory"), 4 * 1024)),
        Arc::new(SharedMemoryStore::open(&db).step("shared store")?),
        Arc::new(PrincipalNamespaceIndex::open(&db).step("principal index")?),
        Arc::clone(&tl),
    ));
    Ok((DistillateWriter::new(Arc::clone(&tl), memory), tl))
}

fn i11(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::distillation::{DigestPayload, DistillationError, DistillationRequest};
    use maos_domain::invariants::i11::{check, Attempt, Observation};
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_domain::ports::DistillationPort;
    use maos_kernel_core::iac::transparency_log::FrameKind;
    let (writer, tl) = distillate_writer(&base.join("i11"), 0xD16E57)?;
    let raw = |intent: &str| {
        tl.insert_frame_event(
            FrameKind::TaskAssign,
            1,
            None,
            intent,
            b"raw-payload",
            FrameOrigin::HumanAuthored,
        );
        tl.last_frame_id()
    };
    let (r0, r1) = (raw("consult"), raw("delegate"));
    let seed_digest = DistillationRequest::new(vec![r0], 1, DigestPayload::Text("d0".into()), None)
        .step("seed request")?;
    let d0 = writer
        .write_distillate(1, seed_digest)
        .step("seed digest")?
        .digest_frame_id;
    let pool = [r0, r1, d0, [0xDE; 16]];
    let mut next = rng(0xD16E57);
    let mut attempts = Vec::new();
    for _ in 0..40 {
        let sources: Vec<[u8; 16]> = (0..next() % 4)
            .map(|_| pool[(next() % pool.len() as u64) as usize])
            .collect();
        let depth = (next() % 4) as u32;
        let request = DistillationRequest {
            source_log_ref: sources.clone(),
            distillation_depth: depth,
            digest_payload: DigestPayload::Text("digest".into()),
            segment_hint: None,
        };
        let mut attempt = Attempt {
            requested_sources: sources.len() as u32,
            requested_depth: depth,
            persisted: false,
            persisted_sources: 0,
            persisted_raw_only: true,
            refusal: None,
        };
        match writer.write_distillate(1, request) {
            Ok(receipt) => {
                attempt.persisted = true;
                attempt.persisted_sources = receipt.effective_source_log_ref.len() as u32;
                attempt.persisted_raw_only = receipt.effective_source_log_ref.iter().all(|id| {
                    matches!(tl.query_frame_by_id(*id), Ok(Some(row)) if row.kind != FrameKind::Distillate)
                });
            }
            Err(DistillationError::AuditChainMissing { .. }) => {
                attempt.refusal = Some("EDigestAuditChainMissing".into());
            }
            Err(other) => attempt.refusal = Some(other.to_string()),
        }
        attempts.push(attempt);
    }
    let persisted = attempts.iter().filter(|a| a.persisted).count();
    let chainless = attempts
        .iter()
        .filter(|a| a.requested_sources == 0 || a.requested_depth == 0)
        .count();
    if persisted == 0 || chainless == 0 {
        return Err(vacuous("needs persisted and chainless attempts"));
    }
    Ok(Measured {
        evidence: format!(
            "{} attempts, {persisted} persisted, {chainless} chainless",
            attempts.len()
        ),
        judged: check(&Observation { attempts }),
    })
}

fn i12(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::frame::{DecisionDispatchPayload, FrameAddress, FramePayload, IacFrame};
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i12::{check, Decision, Observation, WorkingMemoryDigestRefs};
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_domain::memory::{MemoryNamespace, MemoryTier, MemoryValue};
    use maos_domain::ports::MemoryManagerPort;
    use maos_kernel_core::iac::decision_logger::{
        decorate_decision_frame, memory_backed_digest_provider, WORKING_MEMORY_DIGEST_KEY_PREFIX,
    };
    use maos_kernel_core::iac::TransparencyLogAdapter;
    use maos_kernel_core::memory::{
        MemoryManagerAdapter, PrincipalNamespaceIndex, PrivateMemoryStore, SharedMemoryStore,
    };
    use maos_spirit_abi::identity::{FrameKind, SpiritId};
    const SPIRITS: u32 = 4;
    let dir = scratch(base, "i12")?;
    let db = dir.join("audit.db");
    let memory = Arc::new(MemoryManagerAdapter::new(
        Arc::new(PrivateMemoryStore::new(dir.join("memory"), 4 * 1024)),
        Arc::new(SharedMemoryStore::open(&db).step("shared store")?),
        Arc::new(PrincipalNamespaceIndex::open(&db).step("principal index")?),
        Arc::new(TransparencyLogAdapter::open_in_memory(0xD1235)),
    ));
    let mut next = rng(0x1212);
    let mut declared: Vec<Vec<String>> = vec![Vec::new(); SPIRITS as usize];
    for pid in 1..=SPIRITS {
        memory
            .bind_storage_identity(pid, &format!("spirit-{pid}"))
            .step("bind identity")?;
        for n in 0..1 + next() % 5 {
            let name = if next() % 2 == 0 {
                format!("digest-{n}")
            } else {
                format!("raw-inbound-{n}")
            };
            memory
                .write(
                    pid,
                    MemoryTier::Private,
                    &MemoryNamespace::Default,
                    &format!("{WORKING_MEMORY_DIGEST_KEY_PREFIX}{name}"),
                    MemoryValue::Text("ref".into()),
                )
                .step("declare in context")?;
            declared[pid as usize - 1].push(name);
        }
        memory
            .write(
                pid,
                MemoryTier::Private,
                &MemoryNamespace::Default,
                "note:unrelated",
                MemoryValue::Text("x".into()),
            )
            .step("unrelated key")?;
    }
    let provider = memory_backed_digest_provider(
        Arc::clone(&memory) as Arc<dyn MemoryManagerPort + Send + Sync>,
        |sid: &SpiritId| {
            sid.as_str()
                .strip_prefix("spirit-")
                .and_then(|n| n.parse().ok())
        },
    );
    let decisions: Vec<Decision> = (1..=SPIRITS)
        .map(|pid| {
            let frame = IacFrame {
                frame_id: [0u8; 16],
                timestamp_ns: 0,
                logical_clock: 0,
                from: FrameAddress {
                    spirit_id: SpiritId::from(format!("spirit-{pid}").as_str()),
                    host_id: None,
                    role: None,
                },
                to: smallvec::smallvec![],
                kind: FrameKind::DecisionDispatch,
                intent: IntentClass::Standard,
                payload: FramePayload::DecisionDispatch(DecisionDispatchPayload {
                    decision_id: 1,
                    approved: true,
                    working_memory_digest_refs: WorkingMemoryDigestRefs::default(),
                }),
                auto_marker: FrameOrigin::HumanAuthored,
                consent_envelope: None,
                intent_lineage: Default::default(),
            };
            let refs = match decorate_decision_frame(frame, &provider).payload {
                FramePayload::DecisionDispatch(p) => {
                    p.working_memory_digest_refs.as_slice().to_vec()
                }
                _ => Vec::new(),
            };
            Decision {
                declared: declared[pid as usize - 1].clone(),
                refs,
            }
        })
        .collect();
    if decisions.iter().any(|d| d.declared.is_empty()) {
        return Err(vacuous("a Spirit declared no digest in context"));
    }
    Ok(Measured {
        evidence: format!(
            "{} decisions, {} declared refs",
            decisions.len(),
            decisions.iter().map(|d| d.declared.len()).sum::<usize>()
        ),
        judged: check(&Observation { decisions }),
    })
}

fn i13(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::distillation::{DigestPayload, DistillationRequest};
    use maos_domain::invariants::i13::{check, AllowedPromotionSet, Digest, Observation};
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_domain::invariants::i8::A2AIntent;
    use maos_domain::ports::DistillationPort;
    use maos_kernel_core::iac::transparency_log::FrameKind;
    use std::collections::BTreeSet;
    const INTENTS: [&str; 3] = ["consult", "delegate", "inform"];
    let (writer, tl) = distillate_writer(&base.join("i13"), 0x11AEA6E)?;
    let mut next = rng(0x11AEA6E);
    let mut frames: Vec<([u8; 16], BTreeSet<&str>)> = INTENTS
        .iter()
        .map(|intent| {
            tl.insert_frame_event(
                FrameKind::TaskAssign,
                1,
                None,
                intent,
                b"raw-payload",
                FrameOrigin::HumanAuthored,
            );
            (tl.last_frame_id(), BTreeSet::from([*intent]))
        })
        .collect();
    let mut digests = Vec::new();
    for _ in 0..12 {
        let cited: Vec<usize> = (0..1 + next() % 3)
            .map(|_| (next() % frames.len() as u64) as usize)
            .collect();
        let depth = 1 + (cited.iter().filter(|i| **i >= INTENTS.len()).count() as u32).min(1);
        let request = DistillationRequest::new(
            cited.iter().map(|i| frames[*i].0).collect(),
            depth,
            DigestPayload::Text("digest".into()),
            None,
        )
        .step("digest request")?;
        let receipt = writer.write_distillate(1, request).step("write digest")?;
        let sources: BTreeSet<&str> = cited
            .iter()
            .flat_map(|i| frames[*i].1.iter().copied())
            .collect();
        let mut allowed = AllowedPromotionSet::new();
        let consumer_allowed: Vec<String> = INTENTS
            .iter()
            .filter(|_| next() % 2 == 0)
            .map(|s| s.to_string())
            .collect();
        for intent in &consumer_allowed {
            allowed.insert(A2AIntent::new(intent.as_str()));
        }
        let admitted = writer
            .admit_for_consumer(receipt.digest_frame_id, &allowed)
            .is_ok();
        digests.push(Digest {
            source_intents: sources.iter().map(|s| s.to_string()).collect(),
            lineage: receipt
                .intent_lineage
                .as_slice()
                .iter()
                .map(|i| i.as_str().to_string())
                .collect(),
            consumer_allowed,
            admitted,
        });
        frames.push((receipt.digest_frame_id, sources));
    }
    let admitted = digests.iter().filter(|d| d.admitted).count();
    if admitted == 0 || admitted == digests.len() {
        return Err(vacuous("needs admitted and refused digests"));
    }
    Ok(Measured {
        evidence: format!("{} digests, {admitted} admitted", digests.len()),
        judged: check(&Observation { digests }),
    })
}

// ─── I14 ───────────────────────────────────────────────────────────────────

fn i14(base: &Path, _: &EffectiveSettings) -> Produced {
    use maos_domain::frame::EpistemicHaltPayload;
    use maos_domain::halt::{HaltId, HaltState};
    use maos_domain::hot_swap::HotSwapError;
    use maos_domain::invariants::i14::Swap;
    use maos_kernel_core::halt::PendingHaltMetadata;
    use maos_kernel_core::hot_swap::{HotSwapPrecheck, PrecheckOutcome};
    use maos_kernel_core::lifecycle::{UpgradeError, UpgradeOutcome, UpgradePolicy};
    const PREDECESSOR_VERSION: u32 = 1;
    const VARIANTS: [Option<u32>; 3] = [Some(1), Some(2), None];
    let manifest = |version: &str, compat: Option<u32>| {
        let mut text = HEADER.replace("VERSION", version);
        text += "[hot_swap]\nstate_schema_uri = \"maos://schemas/witness\"\nstate_schema_version = 65536\n";
        if let Some(v) = compat {
            text += &format!("[halt_protocol_compatibility]\nversion = {v}\n");
        }
        text
    };
    let runtime = multi_thread()?;
    let mut next = rng(0xA1A1);
    let mut swaps = Vec::new();
    let mut disagreement: Option<&'static str> = None;
    for n in 0..6usize {
        let compat = VARIANTS[n % VARIANTS.len()];
        let halts = 1 + (next() % 3) as usize;
        let harness = Harness::new(base.join(format!("i14-{n}")))?;
        let predecessor = manifest_bundle(&manifest("0.1.0", None))?;
        let successor = harness.write_manifest("successor.toml", &manifest("0.2.0", compat))?;
        let swap = runtime.block_on(async {
            let pid = harness
                .scheduler
                .load("witness", predecessor, WitnessSpirit, 0x1914)
                .await
                .step("load witness")?;
            harness.scheduler.start(pid).await.step("start witness")?;
            harness.policy.mutate(|policy| {
                policy.manifest_scopes.insert(pid, Default::default());
            });
            let before: Vec<_> = (0..halts)
                .map(|k| {
                    let name = format!("verify-halt-{k}");
                    let metadata = PendingHaltMetadata {
                        spirit_pid: pid,
                        spirit_id: "witness".into(),
                        payload: EpistemicHaltPayload {
                            halt_id: name.clone(),
                            tag: "i14".into(),
                            value: 0.9,
                            threshold: Some(0.8),
                            policy_id: "policy:i14".into(),
                            derived_from: "frame:i14".into(),
                        },
                        fired_ns: 7,
                    };
                    (HaltId::new(&name), metadata)
                })
                .collect();
            let mut pending = Vec::new();
            for (id, metadata) in before {
                let id = id.step("halt id")?;
                harness
                    .halt_registry
                    .insert_pending_with_metadata(
                        id.clone(),
                        HaltState::PendingResolution,
                        metadata.clone(),
                    )
                    .step("pending halt")?;
                pending.push((id, metadata));
            }
            let declared: Vec<u32> = compat.into_iter().collect();
            let precheck = HotSwapPrecheck::check(
                &harness.halt_registry,
                pid,
                PREDECESSOR_VERSION,
                &declared,
                65536,
                65536,
            );
            let compatible = compat == Some(PREDECESSOR_VERSION);
            let expected = if compatible {
                PrecheckOutcome::SafeMigrated
            } else {
                PrecheckOutcome::HaltContinuityViolation
            };
            let mut gate_disagreement = (precheck.verdict != expected)
                .then_some("the standalone precheck disagreed with the swap gate");
            let outcome = harness
                .orchestrator
                .upgrade("witness", &successor, UpgradePolicy::HotSwap)
                .await;
            match &outcome {
                Ok(report) if compatible && report.outcome == UpgradeOutcome::Completed => {}
                Err(UpgradeError::HotSwap(HotSwapError::HaltContinuityViolation(_)))
                    if !compatible => {}
                _ => {
                    gate_disagreement = gate_disagreement
                        .or(Some("the swap outcome was not the typed halt-continuity verdict"));
                }
            }
            let kept = pending.iter().all(|(id, metadata)| {
                harness.halt_registry.lookup_state(id) == Some(HaltState::PendingResolution)
                    && harness.halt_registry.lookup_pending_metadata(id).as_ref() == Some(metadata)
            });
            Ok::<_, Unavailable>((
                Swap {
                    halts_before: halts as u32,
                    halts_after: harness.halt_registry.pending_halt_ids().len() as u32,
                    resolution_state_kept: kept,
                    receipted_drains: 0,
                    accepted: matches!(outcome, Ok(report) if report.outcome == UpgradeOutcome::Completed),
                    predecessor_version: PREDECESSOR_VERSION,
                    successor_version: compat,
                },
                gate_disagreement,
            ))
        })?;
        let (swap, gate_disagreement) = swap;
        disagreement = disagreement.or(gate_disagreement);
        swaps.push(swap);
    }
    let accepted = swaps.iter().filter(|s| s.accepted).count();
    let evidence = format!("{} swaps, {accepted} accepted", swaps.len());
    let sufficient = accepted > 0 && accepted < swaps.len();
    let judged = i14_judged(disagreement, swaps);
    decide(
        judged,
        evidence,
        sufficient,
        "needs accepted and refused swaps",
    )
}

// ─── hole 4: the anchored publisher pin ────────────────────────────────────

/// The package the hole-4 leg installs. Inputs, not the control: the control is `anchored_pin`.
const HOLE4_NAME: &str = "claim-hole4-witness";
#[cfg(feature = "network")]
const HOLE4_MANIFEST: &str = r#"[class]
name = "claim-hole4-witness"
version = "1.0.0"
abi = "1.0"
manifest_schema_version = 7
min_substrate_version = "0.1.0-alpha.1"
forms = ["wasm-component"]
artifact = "dist/spirit.wasm"
trust_tier = "public-untrusted"
description = "A package the verify claim leg re-signs."

[capabilities.required.log]
recall = true

[explanation_shape]
required_fields = ["reason"]

[intent_promotion_set]
allowed = ["standard"]

[swap_invariants]
preserve = ["state"]

[posture]
default = "assistive"
allowed_max = "assistive"

[output_shape]
required_fields = ["reply"]

[budget]
context_window_size = 4096
time_cap_seconds = 60

[sandbox]
tier = "T2"

[author]
name = "verify"
"#;

/// A scratch install of one package signed by the seed `[seed; 32]`, as `maosctl spirit install`
/// lays it out, with the registry-root ledger beside it (`installed-pins.json`) naming that same
/// signer: what an install records, and what a writer to the registry root rewrites to match a
/// re-signed package. Returns the manifest path boot reads.
#[cfg(feature = "network")]
fn hole4_install(dir: &Path, seed: u8) -> Result<std::path::PathBuf, Unavailable> {
    let dir = scratch(dir, &format!("signed-by-{seed:02x}"))?;
    witness_install(&dir, HOLE4_NAME, HOLE4_MANIFEST, b"\0asm\x0d\0\x01\0", seed)
}

/// The install layout of a witness package named `name`: `manifest_toml` signed by `[seed; 32]`
/// over `component`, under a registry root made in `dir`.
#[cfg(feature = "network")]
fn witness_install(
    dir: &Path,
    name: &str,
    manifest_toml: &str,
    component: &[u8],
    seed: u8,
) -> Result<std::path::PathBuf, Unavailable> {
    use maos_spirit_cli::publish::{build_signed_package, PublishArgs};
    use std::os::unix::fs::PermissionsExt;
    let (key, manifest, artifact) = (
        dir.join("signing.key"),
        dir.join("source-manifest.toml"),
        dir.join("source-artifact.wasm"),
    );
    std::fs::write(&key, format!("{seed:02x}").repeat(32)).step("signing key")?;
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).step("signing key")?;
    std::fs::write(&manifest, manifest_toml).step("manifest")?;
    std::fs::write(&artifact, component).step("artifact")?;
    let pkg = build_signed_package(&PublishArgs {
        tier: "public_untrusted".into(),
        manifest,
        artifact,
        signing_key: Some(key),
        signing_key_env: None,
        registry_uri: None,
        compliance_claim: None,
        dry_run: true,
    })
    .step("sign the witness package")?;
    let root = scratch(dir, "registry")?;
    let installed = scratch(&root, &format!("installed/{name}/1.0.0-witness"))?;
    std::fs::write(installed.join("manifest.toml"), &pkg.manifest_toml).step("manifest")?;
    std::fs::write(installed.join("artifact.bin"), &pkg.artifact_bytes).step("artifact")?;
    std::fs::create_dir_all(installed.join("dist")).step("dist")?;
    std::fs::write(installed.join("dist/spirit.wasm"), &pkg.artifact_bytes).step("component")?;
    std::fs::write(
        installed.join("signed_package.json"),
        serde_json::to_vec(&pkg).step("package")?,
    )
    .step("signed package")?;
    let ledger = serde_json::json!({
        name: {"publisher": pkg.publisher_pubkey.to_vec(), "versions": {}}
    });
    std::fs::write(
        root.join("installed-pins.json"),
        serde_json::to_vec(&ledger).step("ledger")?,
    )
    .step("ledger")?;
    Ok(installed.join("manifest.toml"))
}

/// The publisher boot acts on for the scratch install signed by `[seed; 32]`: the one
/// `verify_installed_launch` verifies from the package, never the ledger's.
#[cfg(feature = "network")]
fn hole4_publisher(dir: &Path, seed: u8) -> Result<[u8; 32], Unavailable> {
    let manifest = hole4_install(dir, seed)?;
    let crypto = crate::crypto_provider::ring_provider();
    maos_registry::install::verify_installed_launch(
        HOLE4_NAME,
        &manifest,
        crypto.as_ref(),
        "ring",
        &|_| None,
    )
    .map(|launch| launch.publisher)
    .step("verify the installed witness package")
}

/// C-8 `claim.hole4.publisher_pin`: the production boot rule, over a scratch registry root, refuses
/// a package re-signed by another key although the ledger beside it was rewritten to agree, and
/// admits the package the anchor names. The Host's own pins file is reported (D-35.6-05 C), never
/// judged: boot already refuses a bad file.
// maos-control: installed_publisher_pin
#[cfg(feature = "network")]
fn hole4(base: &Path, settings: &EffectiveSettings) -> Produced {
    const ANCHORED: u8 = 0x41;
    const RESIGNED: u8 = 0x42;
    let dir = scratch(base, "hole4")?;
    let anchored = hole4_publisher(&dir, ANCHORED)?;
    // Both rewritten: the package is signed by the second key and the ledger names it too.
    let resigned = hole4_publisher(&dir, RESIGNED)?;
    hole4_judge(
        anchored,
        resigned,
        settings,
        "package re-signed, ledger rewritten",
        &crate::publisher_trust::check_publisher,
    )
}

/// Without the registry install path no package can be signed and laid out, so the leg runs the
/// same pure rule over two scratch publisher keys: the anchored key and a second one.
#[cfg(not(feature = "network"))]
fn hole4(_: &Path, settings: &EffectiveSettings) -> Produced {
    let key = |seed: u8| {
        maos_spirit_cli::signing::derive_keypair(&[seed; 32])
            .map(|(public, _)| public)
            .step("derive a witness key")
    };
    hole4_judge(
        key(0x41)?,
        key(0x42)?,
        settings,
        "second key",
        &crate::publisher_trust::check_publisher,
    )
}

/// The verdict shared by both builds: `rule` is the production anchored rule, applied to the
/// publisher a package is signed by. The key the pins file anchors must pass and another must be
/// refused `Mismatch`; a rule that admits every key fails the leg.
fn hole4_judge(
    anchored: [u8; 32],
    resigned: [u8; 32],
    settings: &EffectiveSettings,
    what: &str,
    rule: &dyn Fn(
        &str,
        &[u8; 32],
        &dyn maos_domain::publisher_trust::PublisherTrustPort,
    ) -> Result<(), maos_domain::publisher_trust::PinRefusal>,
) -> Produced {
    use crate::publisher_trust::PublisherPins;
    use maos_domain::publisher_trust::PinRefusal;
    if anchored == resigned {
        return Err(Unavailable("the two witness keys are the same".into()));
    }
    let pins = PublisherPins::parse(
        serde_json::json!({
            "version": 1,
            "pins": [{"kind": "spirit", "name": HOLE4_NAME, "keys": [
                {"algorithm": "ed25519", "public_key": hex::encode(anchored)}
            ]}]
        })
        .to_string()
        .as_bytes(),
    )
    .step("scratch pins")?;
    let refused = rule(HOLE4_NAME, &resigned, &pins) == Err(PinRefusal::Mismatch);
    let kept = rule(HOLE4_NAME, &anchored, &pins).is_ok();
    let judged = if refused && kept {
        Ok(())
    } else {
        Err(Violation {
            invariant: "hole 4",
            rule: "a publisher key the pins file does not anchor was not refused installed_publisher_mismatch, or the anchored key was refused",
        })
    };
    let host = match settings.get(crate::publisher_trust::FILE_ENV) {
        None => "this Host names no pins file".to_owned(),
        Some(path) => match PublisherPins::from_var(Some(path.into())) {
            Ok(pins) => format!("this Host's pins file holds {} entries", pins.entry_count()),
            Err(error) => format!("this Host's pins file is refused ({})", error.code()),
        },
    };
    Ok(Measured {
        judged,
        evidence: format!("1 key refused ({what}), 1 anchored key admitted; {host}"),
    })
}

// ─── hole 5: validation guarantees launch ──────────────────────────────────

/// What one side of the claim says about one package: the disposition's `(outcome, code,
/// warnings)`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hole5Verdict {
    outcome: String,
    code: Option<String>,
    warnings: Vec<String>,
}

/// One fixture: the verdict the gate list gave, the verdict installed boot gave, and the verdict
/// the fixture is built to get. The expectation is an input of the leg, not of the control.
struct Hole5Case {
    fixture: &'static str,
    list: Hole5Verdict,
    boot: Hole5Verdict,
    outcome: &'static str,
    code: Option<&'static str>,
}

/// The verdict shared by every build shape: the list and boot must agree on every fixture, and
/// each must give the fixture its built verdict (the accepted package accepted, every refused
/// package refused with the first failing gate's code). A compile gate that admits every
/// component fails the second rule even where both sides share it.
fn hole5_judge(cases: &[Hole5Case], what: &str) -> Produced {
    let verdict = |code: Option<&str>| code.map(str::to_owned);
    let disagree = cases.iter().filter(|case| case.list != case.boot).count();
    let unmet = cases
        .iter()
        .filter(|case| {
            [&case.list, &case.boot]
                .into_iter()
                .any(|v| v.outcome != case.outcome || v.code != verdict(case.code))
        })
        .count();
    let judged = if disagree > 0 {
        Err(Violation {
            invariant: "hole 5",
            rule: "the launch gate list and installed boot gave one package different verdicts",
        })
    } else if unmet > 0 {
        Err(Violation {
            invariant: "hole 5",
            rule: "a package was admitted that a launch gate refuses, or refused with the wrong code, or the accepted package was not accepted",
        })
    } else {
        Ok(())
    };
    let accepted = cases.iter().any(|case| case.outcome == "accepted");
    let refused = cases
        .iter()
        .filter(|case| case.outcome == "refused")
        .count();
    // Names only: the fixtures whose two verdicts differ or whose built verdict was not met.
    let faulty: Vec<&str> = cases
        .iter()
        .filter(|case| {
            case.list != case.boot
                || [&case.list, &case.boot]
                    .into_iter()
                    .any(|v| v.outcome != case.outcome || v.code != verdict(case.code))
        })
        .map(|case| case.fixture)
        .collect();
    decide(
        judged,
        format!(
            "{} fixtures ({what}): {accepted_count} accepted, {refused} refused, {disagree} disagreements, {unmet} unmet; at fault: {}",
            cases.len(),
            if faulty.is_empty() { "none".to_owned() } else { faulty.join(", ") },
            accepted_count = cases.iter().filter(|case| case.outcome == "accepted").count(),
        ),
        accepted && refused > 0,
        "needs an accepted and a refused fixture",
    )
}

/// The package the hole-5 leg installs; `{name}` is the fixture's name.
#[cfg(all(feature = "network", feature = "wasm-host"))]
const HOLE5_MANIFEST: &str = r#"[class]
name = "{name}"
description = "launch parity witness"
version = "1.0.0"
abi = "1.0"
manifest_schema_version = 9
min_substrate_version = "0.1.0-alpha.1"
forms = ["wasm-component"]
artifact = "dist/spirit.wasm"
trust_tier = "public-untrusted"
[posture]
default = "assistive"
allowed_max = "assistive"
[output_shape]
required_fields = ["introduction"]
[budget]
context_window_size = 4096
time_cap_seconds = 30
[resources]
fd_max = 64
[sandbox]
tier = "T2"
[scheduling]
priority_weight = 100
idle_window_ms = 2000
[lifecycle]
enabled_hooks = []
[capabilities.required.iac]
send = ["spirit:peer"]
[capabilities.required.log]
recall = true
"#;

/// A component the engine compiles (the empty one) and bytes it refuses: the fixtures' inputs.
#[cfg(all(feature = "network", feature = "wasm-host"))]
const HOLE5_COMPONENT: &[u8] = b"\0asm\x0d\0\x01\0";
#[cfg(all(feature = "network", feature = "wasm-host"))]
const HOLE5_BROKEN: &[u8] = b"\0asm\x0d\0\x01\0\x01\x02\xff\xff";

/// The compile gate the leg hands both sides. When the production runner resolves (a
/// `maos-wasm-runner` beside this executable, as `maos serve` and `maos preflight` find it) and can
/// start, it is the production [`RunnerCompile`](crate::launch_compile::RunnerCompile); otherwise
/// (no runner, or a child that cannot be started here: `launch_gate_unavailable`) the leg falls
/// back to the runner's own `compile_check` in this process, over the bytes it signed (looked up by
/// the digest of the artifact the list verified). `how` says which one answered.
#[cfg(all(feature = "network", feature = "wasm-host"))]
struct Hole5Compile {
    bytes: Vec<([u8; 32], Vec<u8>)>,
    production: Option<crate::launch_compile::RunnerCompile>,
    /// Set once the production child could not answer; every later call uses the fallback.
    fell_back: std::sync::atomic::AtomicBool,
    answered_by_child: std::sync::atomic::AtomicBool,
}

#[cfg(all(feature = "network", feature = "wasm-host"))]
impl Hole5Compile {
    fn new(bytes: Vec<([u8; 32], Vec<u8>)>) -> Self {
        let runner = std::env::current_exe().ok().map(|mut exe| {
            exe.pop();
            exe.push("maos-wasm-runner");
            exe
        });
        Self {
            bytes,
            production: runner
                .filter(|runner| runner.exists())
                .map(crate::launch_compile::RunnerCompile::new),
            fell_back: std::sync::atomic::AtomicBool::new(false),
            answered_by_child: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn how(&self) -> &'static str {
        use std::sync::atomic::Ordering::Relaxed;
        match (self.answered_by_child.load(Relaxed), self.fell_back.load(Relaxed)) {
            (true, false) => "compile gate: the production runner child",
            (true, true) => "compile gate: the production runner child for some fixtures, then the runner's compile_check in this process once the child could not answer (the gate itself is witnessed by launch_compile_35_7 and launch_parity_35_7)",
            (false, _) => "compile gate: the runner's compile_check in this process (no runner child answered here; the gate itself is witnessed by launch_compile_35_7 and launch_parity_35_7)",
        }
    }
}

#[cfg(all(feature = "network", feature = "wasm-host"))]
impl crate::launch_preflight::CompileCheck for Hole5Compile {
    fn check(
        &self,
        artifact: &crate::launch_preflight::Artifact,
    ) -> Result<(), crate::launch_preflight::CompileRefusal> {
        use crate::launch_preflight::{CompileRefusal, CODE_COMPILE_FAILED, CODE_GATE_UNAVAILABLE};
        use maos_wasm_host::compile::{compile_check, CompileFailure};
        use std::sync::atomic::Ordering::Relaxed;
        if let Some(production) = &self.production {
            if !self.fell_back.load(Relaxed) {
                match production.check(artifact) {
                    Err(refusal) if refusal.code == CODE_GATE_UNAVAILABLE => {
                        self.fell_back.store(true, Relaxed);
                    }
                    answer => {
                        self.answered_by_child.store(true, Relaxed);
                        return answer;
                    }
                }
            }
        }
        let digest = artifact.sha256();
        let Some((_, bytes)) = self.bytes.iter().find(|(known, _)| *known == digest) else {
            return Err(CompileRefusal {
                code: CODE_GATE_UNAVAILABLE,
                detail: "the leg holds no bytes for this artifact".into(),
            });
        };
        compile_check(bytes.clone(), artifact.served_imports()).map_err(|failure| CompileRefusal {
            code: match failure {
                CompileFailure::Engine(_) => CODE_GATE_UNAVAILABLE,
                _ => CODE_COMPILE_FAILED,
            },
            detail: failure.to_string(),
        })
    }
}

/// C-8 `claim.hole5.launch_parity`: over a scratch kernel and a scratch registry root, the launch
/// gate list (`launch_preflight::evaluate`, what `maos preflight` runs) and installed boot
/// (`InstalledSpirits::boot`, which evaluates the same list and then admits) give the same
/// `(outcome, code, warnings)` for an accepted package, a package whose publisher the pins do not
/// anchor, a package whose component does not compile, and a package that is both. Boot is run
/// without a session supervisor, so a package the list accepts meets boot's own next step,
/// `spawned_surface_unsupported`: that refusal is read as "accepted, then stopped where this leg
/// has no supervisor". The Host's own files are never judged.
// maos-control: launch_preflight
#[cfg(all(feature = "network", feature = "wasm-host"))]
fn hole5(base: &Path, _: &EffectiveSettings) -> Produced {
    use crate::admission::AdmissionDeps;
    use crate::budget_gate::{BudgetGate, RefusalMode};
    use crate::installed_spirits::InstalledSpirits;
    use crate::launch_preflight::{
        evaluate, CrlFile, Deps, FileHolds, LogYanks, Member, CODE_COMPILE_FAILED,
    };
    use sha2::Digest;
    const ACCEPTED: (&str, u8) = ("claim-hole5-accepted", 0x51);
    const UNANCHORED: (&str, u8) = ("claim-hole5-unanchored", 0x52);
    const BROKEN: (&str, u8) = ("claim-hole5-broken", 0x53);
    const BOTH: (&str, u8) = ("claim-hole5-both", 0x54);

    let dir = scratch(base, "hole5")?;
    let kernel = Harness::new(dir.join("kernel"))?;
    let crypto = crate::crypto_provider::SelectedCrypto {
        name: "ring",
        version: "verify",
        defaulted: false,
        provider: crate::crypto_provider::ring_provider(),
    };
    // (fixture, component, anchored, the verdict it is built to get)
    let fixtures: [(&str, u8, &[u8], bool, &'static str, Option<&'static str>); 4] = [
        (
            UNANCHORED.0,
            UNANCHORED.1,
            HOLE5_COMPONENT,
            false,
            "refused",
            Some("installed_publisher_unanchored"),
        ),
        (
            ACCEPTED.0,
            ACCEPTED.1,
            HOLE5_COMPONENT,
            true,
            "accepted",
            None,
        ),
        (
            BROKEN.0,
            BROKEN.1,
            HOLE5_BROKEN,
            true,
            "refused",
            Some(CODE_COMPILE_FAILED),
        ),
        // Two independent failures: the pin (gate 2) is first, so it gives the code.
        (
            BOTH.0,
            BOTH.1,
            HOLE5_BROKEN,
            false,
            "refused",
            Some("installed_publisher_unanchored"),
        ),
    ];
    let mut manifests = Vec::new();
    let mut anchors = Vec::new();
    let mut bytes = Vec::new();
    for (name, seed, component, anchored, _, _) in &fixtures {
        let work = scratch(&dir, name)?;
        let manifest = witness_install(
            &work,
            name,
            &HOLE5_MANIFEST.replace("{name}", name),
            component,
            *seed,
        )?;
        let publisher = maos_registry::install::verify_installed_launch(
            name,
            &manifest,
            crypto.provider.as_ref(),
            crypto.name,
            &|_| None,
        )
        .map(|launch| launch.publisher)
        .step("verify the installed witness package")?;
        if *anchored {
            anchors.push(serde_json::json!({
                "kind": "spirit", "name": name,
                "keys": [{"algorithm": "ed25519", "public_key": hex::encode(publisher)}]
            }));
        }
        let artifact = std::fs::read(manifest.with_file_name("dist/spirit.wasm"))
            .step("read the installed component")?;
        bytes.push((sha2::Sha256::digest(&artifact).into(), component.to_vec()));
        manifests.push(((*name).to_owned(), manifest));
    }
    let pins = crate::publisher_trust::PublisherPins::parse(
        serde_json::json!({"version": 1, "pins": anchors})
            .to_string()
            .as_bytes(),
    )
    .step("scratch pins")?;
    let compile = Hole5Compile::new(bytes);
    let budget = BudgetGate::new(None, RefusalMode::Warn);
    let archive_root = maos_audit::default_archive_dir();
    let crl = CrlFile::read(&dir.join("crl"), None, crypto.provider.as_ref());
    let yanks = LogYanks::read(&kernel.transparency_log);
    let holds = FileHolds::read(None);
    let known = |id: &str| crate::admission::host_knows(id, &|_| false);
    let grants = crate::foreign::config::ForeignGrants::default();
    let launch_deps = Deps {
        crypto: &crypto,
        pins: &pins,
        providers: None,
        log: &kernel.transparency_log,
        known_recipient: &known,
        promotion_bus: true,
        wasm_engine: true,
        archive_root: &archive_root,
        budget: &budget,
        holds: &holds,
        yanks: &yanks,
        revocations: &crl,
        compile: &compile,
        foreign: None,
        grants: &grants,
    };
    let list: Vec<Hole5Verdict> = manifests
        .iter()
        .map(|(name, manifest)| {
            let evaluation = evaluate(
                &Member {
                    name: name.clone(),
                    manifest: manifest.clone(),
                },
                &launch_deps,
            );
            let disposition = evaluation.disposition;
            Hole5Verdict {
                outcome: disposition.outcome.as_str().to_owned(),
                code: disposition.code.map(str::to_owned),
                warnings: disposition
                    .warnings
                    .iter()
                    .map(|w| (*w).to_owned())
                    .collect(),
            }
        })
        .collect();

    let adapter = maos_wasm_host::WasmHostAdapter::new(Arc::new(
        maos_wasm_host::config::WasmHostConfig::new(dir.join("no-runner"), 10_000_000),
    ));
    let pids = Arc::default();
    let admission = AdmissionDeps {
        scheduler: &kernel.scheduler,
        security: &kernel.security,
        transparency_log: &kernel.transparency_log,
        journal: &kernel.journal,
        memory: &kernel.memory,
        pid_by_spirit_id: &pids,
        hooks: None,
        providers: None,
        iac: Some(&kernel.iac),
        quarantine: None,
        budget: &budget,
    };
    let booted = current_thread()?.block_on(InstalledSpirits::boot(
        manifests.clone(),
        &admission,
        &pins,
        &crypto,
        0x3507,
        false,
        None,
        &crl,
        &compile,
        None,
        #[cfg(all(feature = "network", unix))]
        None,
        Some(&adapter as &dyn maos_host::SpiritHostPort),
        None,
    ));
    let boot_verdict = |name: &str| -> Result<Hole5Verdict, Unavailable> {
        let kept = booted
            .dispositions()
            .get(name)
            .ok_or_else(|| Unavailable("boot kept no disposition for a fixture".into()))?;
        let stopped_at_supervisor = kept.code == Some("spawned_surface_unsupported");
        Ok(Hole5Verdict {
            outcome: if stopped_at_supervisor {
                "accepted"
            } else {
                kept.outcome.as_str()
            }
            .to_owned(),
            code: (!stopped_at_supervisor)
                .then_some(kept.code)
                .flatten()
                .map(str::to_owned),
            warnings: kept.warnings.iter().map(|w| (*w).to_owned()).collect(),
        })
    };
    let mut cases = Vec::new();
    for (((name, _, _, _, outcome, code), list), _) in fixtures.iter().zip(list).zip(&manifests) {
        cases.push(Hole5Case {
            fixture: name,
            list,
            boot: boot_verdict(name)?,
            outcome,
            code: *code,
        });
    }
    // Asked after the list and boot ran: `how` says which compile gate actually answered.
    hole5_judge(
        &cases,
        &format!("scratch registry root, scratch pins, {}", compile.how()),
    )
}

/// Without the registry install path and the WASM host nothing can be signed, installed and
/// compiled, and no installed Spirit boots: the leg judges the pure order and precedence of the
/// two gates of the list the build still has (the anchored publisher pin, gate 2, and budget
/// standing, gate 11) on one fixture that fails both. The first failing gate in list order gives
/// the code; both are listed.
#[cfg(not(all(feature = "network", feature = "wasm-host")))]
fn hole5(_: &Path, _: &EffectiveSettings) -> Produced {
    use crate::budget_gate::{BudgetGate, RefusalMode, Standing};
    use crate::publisher_trust::{check_publisher, PublisherPins};
    use maos_domain::publisher_trust::PinRefusal;
    let key = |seed: u8| {
        maos_spirit_cli::signing::derive_keypair(&[seed; 32])
            .map(|(public, _)| public)
            .step("derive a witness key")
    };
    let (anchored, other) = (key(0x51)?, key(0x52)?);
    let pins = PublisherPins::parse(
        serde_json::json!({"version": 1, "pins": [
            {"kind": "spirit", "name": "claim-hole5-accepted", "keys":
                [{"algorithm": "ed25519", "public_key": hex::encode(anchored)}]},
            {"kind": "spirit", "name": "claim-hole5-both", "keys":
                [{"algorithm": "ed25519", "public_key": hex::encode(anchored)}]},
        ]})
        .to_string()
        .as_bytes(),
    )
    .step("scratch pins")?;
    let policy = crate::budget_policy::BudgetPolicy::parse(
        r#"{"version":1,"delta_ms":1000,"max_admissions":1,"max_outstanding":1,
            "max_attempt_micro_usd":1,"prices":[],
            "budgets":[{"spirit":"claim-hole5-accepted","limit_micro_usd":1}]}"#,
    )
    .step("scratch policy")?;
    let budget = BudgetGate::new(Some(Arc::new(policy)), RefusalMode::Refuse);
    // The list's order over the gates this build has; boot's own order is the same two calls.
    let gates = |name: &str, publisher: &[u8; 32]| -> Vec<Option<&'static str>> {
        vec![
            check_publisher(name, publisher, &pins)
                .err()
                .map(|refusal| match refusal {
                    PinRefusal::Unanchored => "installed_publisher_unanchored",
                    PinRefusal::Mismatch => "installed_publisher_mismatch",
                }),
            (budget.standing(name) == Standing::Refused).then_some("budget_absent"),
        ]
    };
    let verdict = |failing: &[Option<&'static str>]| {
        let first = failing.iter().flatten().next().copied();
        Hole5Verdict {
            outcome: if first.is_some() {
                "refused"
            } else {
                "accepted"
            }
            .to_owned(),
            code: first.map(str::to_owned),
            warnings: Vec::new(),
        }
    };
    let mut cases = Vec::new();
    for (name, publisher, outcome, code) in [
        ("claim-hole5-accepted", anchored, "accepted", None),
        (
            "claim-hole5-both",
            other,
            "refused",
            Some("installed_publisher_mismatch"),
        ),
    ] {
        let listed = gates(name, &publisher);
        // Boot's order: the pin first (before the manifest is read), the budget at admission.
        let mut booted = Vec::new();
        booted.push(
            check_publisher(name, &publisher, &pins)
                .err()
                .map(|refusal| match refusal {
                    PinRefusal::Unanchored => "installed_publisher_unanchored",
                    PinRefusal::Mismatch => "installed_publisher_mismatch",
                }),
        );
        booted.push((budget.standing(name) == Standing::Refused).then_some("budget_absent"));
        cases.push(Hole5Case {
            fixture: name,
            list: verdict(&listed),
            boot: verdict(&booted),
            outcome,
            code,
        });
    }
    hole5_judge(&cases, "pure order of the pin and budget gates")
}

/// The fixture resolver of the hole-1 leg (`maos_domain::outbound::fixture` is test support and
/// the gate fails any production use of it): every name answers one private address.
struct Hole1Resolver(std::net::Ipv4Addr);

impl Hole1Resolver {
    /// The answer of the pure rule: a private address, never dialed.
    const PRIVATE: Self = Self(std::net::Ipv4Addr::new(10, 7, 7, 7));
    /// The answer of the factory paths: loopback, so a declared request reaches only this leg's
    /// own scratch listener.
    #[cfg(feature = "network")]
    const LOOPBACK: Self = Self(std::net::Ipv4Addr::LOCALHOST);
}

impl maos_domain::outbound::ResolveHost for Hole1Resolver {
    fn resolve(
        &self,
        _host: &str,
        _port: u16,
    ) -> Result<Vec<std::net::IpAddr>, maos_domain::outbound::ResolveFailed> {
        Ok(vec![std::net::IpAddr::V4(self.0)])
    }
}

const HOLE1_HOST: &str = "hole1-witness.invalid";

/// The scheme a class's declaration carries and its witness endpoint text.
fn hole1_endpoint(class: maos_domain::outbound_declaration::OutboundClass) -> String {
    use maos_domain::outbound_declaration::Scheme;
    let scheme = class.schemes().last().copied().unwrap_or(Scheme::Https);
    format!("{}://{HOLE1_HOST}:8443", scheme.as_str())
}

/// One class's pure rule: an undeclared private answer, and a literal loopback for a stream class,
/// are refused with an `outbound_*` code, and the same private answer is admitted once the exact
/// endpoint is declared (a rule that refuses everything fails the leg). `Err` names the class.
fn hole1_rule(
    class: maos_domain::outbound_declaration::OutboundClass,
    http: bool,
) -> Result<(), &'static str> {
    use maos_domain::outbound::{Allowance, OutboundPolicy};
    use maos_domain::outbound_declaration::{parse_element, Scheme};
    let resolver = Hole1Resolver::PRIVATE;
    let undeclared = Allowance::new(OutboundPolicy::strict(), Arc::from(Vec::new()));
    let (_, endpoint) = parse_element(&format!("{}={}", class.as_str(), hole1_endpoint(class)))
        .map_err(|_| "a witness declaration did not parse")?;
    let declared = Allowance::new(OutboundPolicy::strict(), Arc::from(vec![endpoint.clone()]));
    let scheme = endpoint.scheme();
    let refused = |code: &str| code.starts_with("outbound_");
    if http {
        let url = format!("{}://{HOLE1_HOST}:8443/", scheme.as_str());
        match undeclared.vet_url(&url, &resolver) {
            Err(refusal) if refused(refusal.code()) => {}
            _ => return Err("an undeclared private answer was not refused"),
        }
        if declared.vet_url(&url, &resolver).is_err() {
            return Err("the declared endpoint was refused");
        }
    } else {
        match undeclared.vet_host_port(scheme, HOLE1_HOST, 8443, &resolver) {
            Err(refusal) if refused(refusal.code()) => {}
            _ => return Err("an undeclared private answer was not refused"),
        }
        match undeclared.vet_host_port(scheme, "127.0.0.1", 8443, &resolver) {
            Err(refusal) if refused(refusal.code()) => {}
            _ => return Err("an undeclared loopback address was not refused"),
        }
        if declared
            .vet_host_port(scheme, HOLE1_HOST, 8443, &resolver)
            .is_err()
        {
            return Err("the declared endpoint was refused");
        }
        // Declared in another class's scheme admits nothing.
        if !matches!(scheme, Scheme::Http | Scheme::Https)
            && declared
                .vet_host_port(Scheme::Https, HOLE1_HOST, 8443, &resolver)
                .is_ok()
        {
            return Err("a declaration of another scheme admitted the endpoint");
        }
    }
    Ok(())
}

/// The production HTTP port of `class` built over `declarations` and the fixture resolver:
/// this is `outbound_io::for_class` (and `registry_port`), not a copy of it.
#[cfg(feature = "network")]
fn hole1_port(
    class: maos_domain::outbound_declaration::OutboundClass,
    declarations: &maos_domain::outbound_declaration::Declarations,
) -> Result<maos_domain::outbound::PolicedPort, Unavailable> {
    use crate::outbound_io::{for_class, Inner};
    use maos_domain::outbound::OutboundPolicy;
    use maos_domain::outbound_declaration::OutboundClass;
    let timed = || Inner::TimedHttp(maos_secrets::timed_http::Timeouts::default());
    let recipe = match class {
        OutboundClass::Provider | OutboundClass::Mcp => Inner::Kernel,
        OutboundClass::Registry => {
            return crate::outbound_io::registry_port(
                declarations,
                "http://127.0.0.1:9/mcp",
                &maos_registry::security::RegistrySecurityConfig::development_loopback(),
                Hole1Resolver::LOOPBACK,
            )
            .step("the registry port");
        }
        _ => timed(),
    };
    Ok(for_class(
        class,
        declarations,
        Hole1Resolver::LOOPBACK,
        OutboundPolicy::strict(),
        recipe,
    ))
}

/// One HTTP class through its production factory path (`build`): the witness name answers loopback
/// (so the declared request can only reach a scratch listener of this leg, which hangs up), an
/// undeclared request is refused with an `outbound_*` code, and the same request is not refused by
/// the policy once its exact endpoint is declared in the class. A factory that stops passing
/// declarations to its policy fails the second half.
#[cfg(feature = "network")]
fn hole1_http(
    class: maos_domain::outbound_declaration::OutboundClass,
    build: &dyn Fn(
        maos_domain::outbound_declaration::OutboundClass,
        &maos_domain::outbound_declaration::Declarations,
    ) -> Result<maos_domain::outbound::PolicedPort, Unavailable>,
) -> Result<Result<(), &'static str>, Unavailable> {
    use maos_domain::outbound_declaration::Declarations;
    use maos_domain::ports::io_subsystem::{IoError, IoSubsystemPort};
    use std::sync::atomic::{AtomicBool, Ordering};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").step("a scratch listener")?;
    listener.set_nonblocking(true).step("a scratch listener")?;
    let port = listener.local_addr().step("a scratch listener")?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let halt = Arc::clone(&stop);
    let hangup = std::thread::spawn(move || {
        while !halt.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok(_) => {}
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(2)),
            }
        }
    });
    let url = format!("https://{HOLE1_HOST}:{port}/");
    let outbound_refusal = |result: Result<Vec<u8>, IoError>| matches!(result, Err(IoError::InvalidUrl(code)) if code.starts_with("outbound_"));
    let verdict = (|| {
        let undeclared = build(class, &Declarations::default())?;
        if !outbound_refusal(undeclared.http_get(&url)) {
            return Ok(Err(
                "an undeclared private answer reached the HTTP factory's port",
            ));
        }
        let declarations = Declarations::parse(&format!("{}=https://{HOLE1_HOST}:{port}", class))
            .step("the witness declaration")?;
        let declared = build(class, &declarations)?;
        if outbound_refusal(declared.http_get(&url)) {
            return Ok(Err(
                "a declared endpoint was refused by the HTTP factory's port",
            ));
        }
        Ok(Ok(()))
    })();
    stop.store(true, Ordering::SeqCst);
    let _ = hangup.join();
    verdict
}

/// C-8 `claim.hole1.outbound`: for each HTTP class the production factory and for each stream class
/// the stream vetting refuse a private answer nobody declared, and admit it once the exact endpoint
/// is declared. Reports how many declarations this Host holds per class, never their values and
/// never judged (D-35.3-07 C). Without `network` the HTTP classes run the domain rule only
/// (D-35.3-08 A) and the evidence says which HTTP consumers this build lacks.
// maos-control: outbound_policy
fn hole1(_: &Path, settings: &EffectiveSettings) -> Produced {
    use maos_domain::outbound_declaration::{Declarations, OutboundClass};
    const STREAMS: [OutboundClass; 4] = [
        OutboundClass::Siem,
        OutboundClass::Cohort,
        OutboundClass::WorkerEgress,
        OutboundClass::Postgres,
    ];
    let mut judged = Ok(());
    let mut fail = |rule: &'static str| {
        if judged.is_ok() {
            judged = Err(Violation {
                invariant: "hole 1",
                rule,
            });
        }
    };
    let (mut http, mut streams) = (0u32, 0u32);
    #[cfg_attr(not(feature = "network"), allow(unused_mut, unused_variables))]
    let mut factory = 0u32;
    for class in OutboundClass::ALL {
        let is_stream = STREAMS.contains(&class);
        // Worker egress is an HTTP upstream reached through its own stream vetting.
        match hole1_rule(class, !is_stream) {
            Ok(()) if is_stream => streams += 1,
            Ok(()) => http += 1,
            Err(rule) => fail(rule),
        }
        #[cfg(feature = "network")]
        if !is_stream {
            match hole1_http(class, &hole1_port)? {
                Ok(()) => factory += 1,
                Err(rule) => fail(rule),
            }
        }
    }
    let built = if cfg!(feature = "network") {
        format!("{factory} through outbound_io::for_class or registry_port")
    } else {
        "none through the factory: this build has no HTTP consumers (no `network`), so the domain rule alone was run".to_owned()
    };
    let host = match crate::outbound_io::declarations_from_var(
        settings
            .get(crate::outbound_io::DECLARATIONS_ENV)
            .map(std::ffi::OsString::from),
    ) {
        Err(_) => "this Host's outbound declarations are refused at boot".to_owned(),
        Ok(declarations) if declarations.is_empty() => "this Host declares none".to_owned(),
        Ok(declarations) => {
            let counts = OutboundClass::ALL
                .into_iter()
                .filter_map(|class| {
                    let n = Declarations::for_class(&declarations, class).len();
                    (n > 0).then(|| format!("{} {n}", class.as_str()))
                })
                .collect::<Vec<_>>();
            format!("this Host declares {}", counts.join(", "))
        }
    };
    Ok(Measured {
        judged,
        evidence: format!(
            "{http} HTTP classes and {streams} stream classes refused an undeclared private answer and admitted it once declared ({built}); {host}"
        ),
    })
}

/// The three decisions of the hole-3 leg: what each production rule answered for a witness the
/// leg built. `None` is "admitted".
#[cfg_attr(not(all(feature = "network", unix)), allow(dead_code))]
pub(crate) struct Hole3Guard {
    /// The router guard's answer for a subject whose configured limit is zero.
    pub zero: Option<String>,
    /// `WorkerMeter::begin`'s answer for a Worker attempt of a subject the ledger already halted.
    pub worker: Option<String>,
}

/// The verdict shared by both builds: an unbudgeted subject under `refuse` is `Refused`, and (with
/// `network`) the router guard refuses a zero budget `budget_zero` and the Worker meter refuses an
/// over-budget Worker attempt `budget_halted`. A rule that admits any of them fails the leg.
pub(crate) fn hole3_judge(
    unbudgeted: crate::budget_gate::Standing,
    guard: Option<&Hole3Guard>,
    settings: &EffectiveSettings,
) -> Produced {
    use crate::budget_gate::{RefusalMode, Standing, CODE_ZERO, REFUSAL_ENV};
    let rule = if unbudgeted != Standing::Refused {
        Some("an unbudgeted subject was not refused under budget_refusal = refuse")
    } else if guard.is_some_and(|g| g.zero.as_deref() != Some(CODE_ZERO)) {
        Some("a zero budget was not refused budget_zero by the router guard")
    } else if guard.is_some_and(|g| g.worker.as_deref() != Some("budget_halted")) {
        Some("an over-budget Worker attempt was not refused budget_halted before the provider")
    } else {
        None
    };
    let mode = match settings.get(REFUSAL_ENV).map(RefusalMode::parse) {
        None => Ok(RefusalMode::Warn),
        Some(parsed) => parsed,
    };
    let host = match mode {
        Ok(RefusalMode::Refuse) => {
            "this Host refuses unbudgeted Spirits (budget_refusal = refuse)".to_owned()
        }
        Ok(RefusalMode::Warn) => "this Host does not refuse unbudgeted Spirits (budget_refusal = warn, the v1.2.0 default)".to_owned(),
        Err(_) => "this Host's budget_refusal is refused at boot".to_owned(),
    };
    let policy = match settings.get(crate::budget_policy::POLICY_FILE_ENV) {
        None => "names no budget policy file",
        Some(_) => "names a budget policy file",
    };
    let measured = match guard {
        Some(_) => "1 unbudgeted subject refused under refuse, 1 zero budget refused budget_zero, 1 over-budget Worker attempt refused budget_halted",
        None => "1 unbudgeted subject refused under refuse; this build has no `network` and `unix` (no router guard and no Worker egress), so BudgetGate::standing alone was run",
    };
    Ok(Measured {
        judged: rule.map_or(Ok(()), |rule| {
            Err(Violation {
                invariant: "hole 3",
                rule,
            })
        }),
        evidence: format!("{host}; {measured}; the Host {policy} (never judged)"),
    })
}

/// A scratch policy: one priced model, a subject with a tiny limit (halted by one large settle), a
/// zero-limit subject and one budgeted subject the witnesses never use.
#[cfg(all(feature = "network", unix))]
const HOLE3_POLICY: &str = r#"{
    "version": 1, "delta_ms": 1000000, "max_admissions": 100, "max_outstanding": 100,
    "max_attempt_micro_usd": 1000000,
    "prices": [{"provider": "anthropic", "model": "hole3-model", "in_micro_per_1k": 1000,
                "out_micro_per_1k": 1000, "max_input_tokens": 10000, "default": true}],
    "budgets": [
        {"spirit": "hole3-limited", "limit_micro_usd": 1},
        {"spirit": "hole3-zero", "limit_micro_usd": 0},
        {"spirit": "hole3-listed", "limit_micro_usd": 1000000}
    ]
}"#;

#[cfg(all(feature = "network", unix))]
struct Hole3Clock;

#[cfg(all(feature = "network", unix))]
impl maos_domain::approval_hold::HoldClock for Hole3Clock {
    fn mono_ns(&self) -> u64 {
        0
    }
    fn wall_ns(&self) -> u64 {
        1_700_000_000_000_000_000
    }
}

/// C-8 `claim.hole3.metering`: over a scratch ledger and policy, `BudgetGate::standing` refuses an
/// unbudgeted subject under `refuse`, the router guard refuses a zero budget `budget_zero`, and
/// `WorkerMeter::begin` refuses a Worker attempt of a subject the ledger has already halted
/// `budget_halted`, before any provider connection exists. The Host's own policy file is named,
/// never judged, and an unbudgeted Spirit is refused only where the Host sets `refuse`.
// maos-control: budget_spend_guard
#[cfg(all(feature = "network", unix))]
fn hole3(_: &Path, settings: &EffectiveSettings) -> Produced {
    use crate::budget_control::{BudgetControl, Resolver};
    use crate::budget_deny::DenyPublisher;
    use crate::budget_gate::{BudgetGate, RefusalMode};
    use crate::budget_policy::BudgetPolicy;
    use crate::egress_budget::Binding;
    use crate::egress_usage::{default_providers, ProviderKind, WorkerMeter};
    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
    use maos_egress::{Attempt, BeginOutcome, UsageSink};
    use maos_kernel_core::capability::cap_policy::PolicyTable;
    use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
    use maos_providers::ProviderError;
    const ZERO_PID: u32 = 0x3501;
    const WORKER_PID: u32 = 0x3502;
    let policy = Arc::new(BudgetPolicy::parse(HOLE3_POLICY).step("the scratch policy")?);
    let gate = BudgetGate::new(Some(Arc::clone(&policy)), RefusalMode::Refuse);
    let unbudgeted = gate.standing("hole3-unlisted");

    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0x3503));
    let control = BudgetControl::open(
        Arc::clone(&policy),
        Arc::clone(&log),
        Arc::new(Hole3Clock),
        0x3503,
        Arc::new(PolicyTable::new()),
        Arc::new(DenyPublisher::default()),
    )
    .step("the scratch ledger")?;
    control.set_resolver(Resolver {
        instance_of: Box::new(|pid| (pid == ZERO_PID).then(|| ("hole3-zero".to_owned(), 1))),
        pid_of: Box::new(|_| None),
    });
    control.tick().step("the first reconciliation tick")?;

    // The router guard, for a Spirit whose configured limit is zero.
    let token = CapabilityToken::new(TokenId([3; 16]), ZERO_PID, u64::MAX, [0; 64]);
    let request = InferenceRequest::new(
        ZERO_PID,
        token,
        "witness".into(),
        InferenceOptions::default(),
        Some("anthropic".into()),
        Vec::new(),
    );
    let zero = match control.resolve("anthropic", &request) {
        Err(ProviderError::ProviderRejected {
            status: 503, body, ..
        }) => Some(body),
        _ => None,
    };

    // One Worker attempt, settled far above its limit, then a reconciliation tick: the subject is
    // halted. Its next attempt must be refused by the meter, with no connection to a provider.
    let price = policy
        .price("anthropic", "hole3-model")
        .step("the scratch price row")?;
    let seeded = control
        .reserve_egress("hole3-seed", "hole3-limited", WORKER_PID, price, 1_000)
        .map_err(|_| Unavailable("the over-budget witness could not be reserved".into()))?;
    control.settle_egress(seeded, Some((1_000_000, 0)));
    control.tick().step("the breach reconciliation tick")?;
    log.egress_attempt_init()
        .step("the scratch egress journal")?;
    let destination = default_providers()
        .into_iter()
        .find(|(_, kind)| *kind == ProviderKind::Anthropic)
        .map(|(destination, _)| destination)
        .step("the Anthropic endpoint")?;
    let meter = WorkerMeter::new(
        Arc::clone(&log),
        WORKER_PID,
        None,
        default_providers(),
        vec![(ProviderKind::Anthropic, "hole3-model".to_owned())],
        0,
    )
    .with_budget(Binding {
        subject: "hole3-limited".to_owned(),
        control: Arc::clone(&control),
    });
    let worker = match meter.begin(&Attempt {
        destination: &destination,
        method: "POST",
        route: "/v1/messages",
        body: br#"{"model":"hole3-model","max_tokens":10,"messages":[]}"#,
        content_encoded: false,
    }) {
        Ok(BeginOutcome::Refused(code)) => Some(code.to_owned()),
        _ => None,
    };
    hole3_judge(unbudgeted, Some(&Hole3Guard { zero, worker }), settings)
}

/// Without the router guard and the Worker egress (`network`) only the start gate exists.
// maos-control: budget_spend_guard
#[cfg(not(all(feature = "network", unix)))]
fn hole3(_: &Path, settings: &EffectiveSettings) -> Produced {
    use crate::budget_gate::{BudgetGate, RefusalMode};
    use crate::budget_policy::BudgetPolicy;
    let policy = BudgetPolicy::parse(
        r#"{"version": 1, "delta_ms": 1000000, "max_admissions": 100, "max_outstanding": 100,
            "max_attempt_micro_usd": 1000000,
            "prices": [{"provider": "anthropic", "model": "hole3-model", "in_micro_per_1k": 1000,
                        "out_micro_per_1k": 1000, "max_input_tokens": 10000, "default": true}],
            "budgets": [{"spirit": "hole3-listed", "limit_micro_usd": 1000000}]}"#,
    )
    .step("the scratch policy")?;
    let gate = BudgetGate::new(Some(Arc::new(policy)), RefusalMode::Refuse);
    hole3_judge(gate.standing("hole3-unlisted"), None, settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIOLATION: Violation = Violation {
        invariant: "I1",
        rule: "a recorded violation",
    };

    #[test]
    fn a_recorded_violation_is_a_verdict_even_when_evidence_is_thin() {
        let measured = decide(Err(VIOLATION), "counts".into(), false, "needs more")
            .expect("a violation is measured, not unavailable");
        assert_eq!(measured.judged, Err(VIOLATION));
    }

    /// The hole-1 leg judges each HTTP class through the factory it is handed: the production one
    /// passes both halves, a factory that ignores declarations fails the admitted half, and one
    /// that admits everything fails the refused half.
    #[cfg(feature = "network")]
    #[test]
    fn the_hole_1_leg_fails_a_factory_that_ignores_declarations_or_admits_everything() {
        use maos_domain::outbound::OutboundPolicy;
        use maos_domain::outbound_declaration::{Declarations, OutboundClass};
        for class in [
            OutboundClass::Provider,
            OutboundClass::Registry,
            OutboundClass::Kms,
            OutboundClass::Otlp,
        ] {
            assert_eq!(hole1_http(class, &hole1_port).unwrap(), Ok(()), "{class}");
            let ignoring = |class: OutboundClass, _: &Declarations| {
                hole1_port(class, &Declarations::default())
            };
            assert_eq!(
                hole1_http(class, &ignoring).unwrap(),
                Err("a declared endpoint was refused by the HTTP factory's port"),
                "{class}"
            );
        }
        let admitting = |class: OutboundClass, declarations: &Declarations| {
            Ok(crate::outbound_io::for_class(
                class,
                declarations,
                Hole1Resolver::LOOPBACK,
                OutboundPolicy::strict().allow_private(),
                crate::outbound_io::Inner::TimedHttp(maos_secrets::timed_http::Timeouts::default()),
            ))
        };
        assert_eq!(
            hole1_http(OutboundClass::Kms, &admitting).unwrap(),
            Err("an undeclared private answer reached the HTTP factory's port")
        );
    }

    #[test]
    fn a_halt_needs_a_confirmed_crossing_and_a_disagreement_is_a_violation() {
        assert!(record_run_up(false, 4, 4).is_none());
        assert!(record_run_up(true, 4, 4).is_some());
        let unconfirmed = i7_judged(1, vec![], vec![]).unwrap_err();
        assert_eq!(unconfirmed.invariant, "I7");
        assert!(i7_judged(0, vec![], vec![]).is_ok());
        let disagreed = i14_judged(Some("precheck disagreed"), vec![]).unwrap_err();
        assert_eq!(disagreed.invariant, "I14");
        assert!(i14_judged(None, vec![]).is_ok());
    }

    #[test]
    fn an_unobtainable_halt_receipt_after_a_halt_decision_is_an_unconfirmed_halt() {
        let dir = tempfile::tempdir().unwrap();
        let refused = i7_halt_run(dir.path(), 0, |_, _, _, _| false)
            .expect("the run-up itself was measurable");
        assert!(refused.is_none(), "no receipt must not be a halt");
        let received = i7_halt_run(dir.path(), 1, |tl, journal, registry, payload| {
            maos_kernel_core::halt::invoke_halt(tl, journal, registry, payload, 1, "spirit-1", 0x17)
                .is_ok()
        })
        .expect("measurable");
        assert!(received.is_some());
    }

    #[test]
    fn an_unconfirmed_halt_is_returned_before_a_later_setup_failure_can_hide_it() {
        let dir = tempfile::tempdir().unwrap();
        // Run 1's journal cannot be opened: a later `?` must never discard run 0's violation.
        std::fs::create_dir(dir.path().join("journal-1.sqlite")).unwrap();
        let (halts, unhalted) = i7_runs(dir.path(), |_, _, _, _| false)
            .expect("the observed violation outranks a later setup error");
        assert!(halts.is_empty());
        assert_eq!(unhalted, 1);
        let violation = i7_judged(unhalted, vec![], halts).unwrap_err();
        assert_eq!(violation.invariant, "I7");
    }

    #[test]
    fn thin_evidence_without_a_violation_is_unavailable_and_sufficient_evidence_judges() {
        let unavailable = decide(Ok(()), "counts".into(), false, "needs more").unwrap_err();
        assert!(unavailable.0.contains("needs more"));
        assert!(decide(Ok(()), "counts".into(), true, "needs more")
            .unwrap()
            .judged
            .is_ok());
    }

    /// A rule that admits every key fails the leg, in every build shape.
    #[test]
    fn the_hole_4_leg_fails_when_the_rule_admits_every_key() {
        let permissive =
            |_: &str, _: &[u8; 32], _: &dyn maos_domain::publisher_trust::PublisherTrustPort| Ok(());
        let measured = hole4_judge(
            [1; 32],
            [2; 32],
            &EffectiveSettings::default(),
            "test",
            &permissive,
        )
        .expect("measurable");
        assert_eq!(measured.judged.unwrap_err().invariant, "hole 4");
    }

    /// E35 C-8 / hole 4: over a scratch registry root the production rule refuses the package a
    /// second key signed although its ledger was rewritten to agree, and admits the anchored key's
    /// package; the Host's own pins file is reported, never judged.
    #[cfg(feature = "network")]
    #[test]
    fn the_hole_4_leg_judges_a_resigned_package_over_the_production_rule() {
        let dir = tempfile::tempdir().unwrap();
        let measured = hole4(dir.path(), &EffectiveSettings::default()).expect("measurable");
        assert_eq!(measured.judged, Ok(()));
        assert!(
            measured.evidence.contains("names no pins file"),
            "{}",
            measured.evidence
        );
        let relative = EffectiveSettings::from_vars([(
            crate::publisher_trust::FILE_ENV.to_owned(),
            "relative/pins.json".to_owned(),
        )]);
        let measured = hole4(dir.path(), &relative).expect("measurable");
        assert_eq!(
            measured.judged,
            Ok(()),
            "an unprotected Host file is reported, not judged"
        );
        assert!(
            measured.evidence.contains("publisher_pins_unprotected"),
            "{}",
            measured.evidence
        );
    }

    /// The hole-3 leg judges the three production decisions it is handed: the real ones pass; a
    /// start gate that admits an unbudgeted Spirit, a router guard that admits a zero budget and a
    /// Worker meter that admits an over-budget attempt each fail it.
    #[cfg(all(feature = "network", unix))]
    #[test]
    fn the_hole_3_leg_fails_a_rule_that_admits_an_unbudgeted_zero_or_over_budget_attempt() {
        use crate::budget_gate::Standing;
        let host = EffectiveSettings::default();
        let guard = |zero: Option<&str>, worker: Option<&str>| Hole3Guard {
            zero: zero.map(str::to_owned),
            worker: worker.map(str::to_owned),
        };
        let real = guard(Some("budget_zero"), Some("budget_halted"));
        assert_eq!(
            hole3_judge(Standing::Refused, Some(&real), &host)
                .unwrap()
                .judged,
            Ok(())
        );
        for (standing, bad, why) in [
            (
                Standing::Unbudgeted,
                &real,
                "an unbudgeted subject was not refused",
            ),
            (
                Standing::Refused,
                &guard(None, Some("budget_halted")),
                "a zero budget was not refused",
            ),
            (
                Standing::Refused,
                &guard(Some("budget_zero"), None),
                "an over-budget Worker attempt was not refused",
            ),
            (
                Standing::Refused,
                &guard(Some("budget_zero"), Some("budget_unpriced")),
                "an over-budget Worker attempt was not refused",
            ),
        ] {
            let measured = hole3_judge(standing, Some(bad), &host).unwrap();
            let violation = measured.judged.expect_err(why);
            assert!(violation.rule.starts_with(why), "{}", violation.rule);
        }
    }

    /// The production witnesses themselves, over a scratch ledger: all three refuse.
    #[cfg(all(feature = "network", unix))]
    #[test]
    fn the_hole_3_leg_passes_on_the_production_rules() {
        let dir = tempfile::tempdir().unwrap();
        let measured = hole3(dir.path(), &EffectiveSettings::default()).expect("measurable");
        assert_eq!(measured.judged, Ok(()), "{}", measured.evidence);
        assert!(
            measured.evidence.starts_with("this Host does not refuse unbudgeted Spirits (budget_refusal = warn, the v1.2.0 default);"),
            "{}",
            measured.evidence
        );
    }

    fn hole5_verdict(outcome: &str, code: Option<&str>) -> Hole5Verdict {
        Hole5Verdict {
            outcome: outcome.to_owned(),
            code: code.map(str::to_owned),
            warnings: Vec::new(),
        }
    }

    fn hole5_case(
        fixture: &'static str,
        list: Hole5Verdict,
        boot: Hole5Verdict,
        outcome: &'static str,
        code: Option<&'static str>,
    ) -> Hole5Case {
        Hole5Case {
            fixture,
            list,
            boot,
            outcome,
            code,
        }
    }

    /// The judge passes agreeing, correct verdicts; it fails a list and a boot that disagree, a
    /// compile gate that admits an uncompilable component on both sides, and a fixture that was
    /// refused with another gate's code.
    #[test]
    fn the_hole_5_leg_fails_a_list_that_diverges_or_a_compile_gate_that_admits_everything() {
        let accepted = || hole5_verdict("accepted", None);
        let refused = |code| hole5_verdict("refused", Some(code));
        let good = |name| hole5_case(name, accepted(), accepted(), "accepted", None);
        let broken = |list, boot| {
            hole5_case(
                "broken",
                list,
                boot,
                "refused",
                Some("launch_compile_failed"),
            )
        };
        let judge = |cases: &[Hole5Case]| hole5_judge(cases, "test").unwrap().judged;
        assert_eq!(
            judge(&[
                good("a"),
                broken(
                    refused("launch_compile_failed"),
                    refused("launch_compile_failed")
                ),
            ]),
            Ok(())
        );
        let disagree = judge(&[
            good("a"),
            broken(refused("launch_compile_failed"), accepted()),
        ])
        .unwrap_err();
        assert!(
            disagree.rule.contains("different verdicts"),
            "{}",
            disagree.rule
        );
        // Both sides share an always-admit compile gate: they agree, and the fixture is not refused.
        let admitted = judge(&[good("a"), broken(accepted(), accepted())]).unwrap_err();
        assert_eq!(admitted.invariant, "hole 5");
        assert!(admitted.rule.contains("admitted"), "{}", admitted.rule);
        let wrong = judge(&[
            good("a"),
            broken(
                refused("installed_publisher_unanchored"),
                refused("installed_publisher_unanchored"),
            ),
        ])
        .unwrap_err();
        assert!(wrong.rule.contains("wrong code"), "{}", wrong.rule);
        // No accepted fixture is thin evidence, not a pass.
        assert!(hole5_judge(
            &[broken(
                refused("launch_compile_failed"),
                refused("launch_compile_failed")
            )],
            "test"
        )
        .is_err());
    }

    /// The leg over the production list and boot, in every build shape: it passes, and says what
    /// it compared.
    #[test]
    fn the_hole_5_leg_passes_on_the_production_gate_list_and_boot() {
        let dir = tempfile::tempdir().unwrap();
        let measured = hole5(dir.path(), &EffectiveSettings::default()).expect("measurable");
        assert!(
            measured.evidence.contains("compile gate: the "),
            "the evidence names the gate that answered: {}",
            measured.evidence
        );
        assert!(
            !measured.evidence.contains("in-process compile"),
            "{}",
            measured.evidence
        );
        assert_eq!(measured.judged, Ok(()), "{}", measured.evidence);
        assert!(
            measured.evidence.contains("0 disagreements"),
            "{}",
            measured.evidence
        );
    }

    /// A production runner that cannot start here (`launch_gate_unavailable`) is not a verdict on the
    /// fixtures: the leg falls back to the in-process compile, says so, and still passes.
    #[cfg(all(feature = "network", feature = "wasm-host"))]
    #[test]
    fn the_hole_5_leg_falls_back_when_the_runner_child_cannot_answer() {
        let dir = tempfile::tempdir().unwrap();
        let compile = Hole5Compile {
            bytes: Vec::new(),
            production: Some(crate::launch_compile::RunnerCompile::new(
                dir.path().join("no-such-runner"),
            )),
            fell_back: std::sync::atomic::AtomicBool::new(false),
            answered_by_child: std::sync::atomic::AtomicBool::new(false),
        };
        assert!(
            compile.how().contains("in this process"),
            "{}",
            compile.how()
        );
        // Answered by the child, with no fall-back: the evidence says the child answered.
        compile
            .answered_by_child
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(
            compile.how().contains("the production runner child")
                && !compile.how().contains("in this process"),
            "{}",
            compile.how()
        );
        // A mixed run: the child answered one compile, the fallback another.
        compile
            .fell_back
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let mixed = compile.how();
        assert!(
            mixed.contains("production runner child for some fixtures")
                && mixed.contains("in this process")
                && !mixed.contains("no runner child answered"),
            "{mixed}"
        );
    }
}
