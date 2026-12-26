//! Story 24.4 — policy-driven containment (Epic 24 exit session for R4).
//!
//! A real Observer signal becomes a journaled door command only when an operator-installed rule
//! authorizes that source, kind, subject, confidence, action and target; the command is
//! submitted through the door's ordinary admission as the Host-minted `policy:<rule>` actor.
//!
//! # What is real
//! * **The signal**: the production `Observer` (built by the shared
//!   `policy_containment::observer_with`, which installs the configured watches) fed a
//!   `scalar.tap` payload through its live `on_telemetry_event` hook; its typed anomaly reaches
//!   the Host through `ContainmentIntake::tap`, the same tap `HookPump::activity_sink` installs.
//! * **The command path**: the real `OperatorDoor` (real scheduler with five real running
//!   Spirits, real Transparency/Approval logs in a temp dir) with the real `OperatorAdmission`
//!   over a Cedar operator policy FILE that names the `policy:<rule>` actors; the reconciler
//!   calls `admit` + `submit` exactly as an HTTP request would.
//! * **Effects are read live**: lifecycle from the control block, posture from the policy table,
//!   unload from the scheduler, revocation from the capability registry. A journal row alone
//!   never passes.
//!
//! # What is scripted (and why)
//! * Time: the matrix uses a manual monotonic clock; the AC3 deadline witness uses the real one.
//! * Token ownership: the kernel registry exposes no token-to-owner lookup, so the production
//!   default (`NoOwnershipProof`) refuses every revoke rule; the tests install a table recorded
//!   at mint (a fixture seam, stated here) to exercise the revoke variant, and separately prove
//!   the production default refuses.
//! * The hook pump's own scheduling is covered by `hook_pump_17_4`; here the Observer hook is
//!   called directly.
use super::*;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_bin::operator_door::{BinPrivateOps, DoorProbe, OperatorDoor};
use maos_bin::operator_wiring::OperatorAdmission;
use maos_bin::policy_containment::{
    observer_with, Action, ConfigError, Containment, ContainmentConfig, ContainmentIntake,
    Incarnation, IncarnationSource, MonoClock, NoOwnershipProof, Observation, OutcomeKind,
    SystemMono, TokenOwnership, INTAKE_CAPACITY,
};
use maos_control::{OperatorCommandPort, OperatorHttpConfig, OperatorHttpServer};
use maos_domain::ports::{ActorProjection, TrustedRuleLoader};
use maos_kernel_core::capability::cap_policy::PolicyTableInner;
use maos_kernel_core::security::manifest::{EpistemicAction, EpistemicPolicySection, Posture};
use maos_kernel_core::security::posture::PostureState;
use maos_spirit_abi::ctx::{CapabilityHandle, Ctx, MailboxHandle};
use maos_spirit_abi::lifecycle::{Spirit as _, TelemetryEventPayload};
use observer::{ActivitySink, AnomalyKind, ObservedActivity, ObserverSurface};

const PAUSE: &str = SPIRIT; // hello-spirit
const UNLOAD: &str = "s-unload";
const POSTURE: &str = "s-posture";
const REVOKE: &str = "s-revoke";
const CONTROL: &str = "s-control";
const TAG: &str = "belief_variance";
/// Inside the watch band `[0.5, 0.7)` of the configured watch, below the kernel halt at 0.7.
const DRIFT: f64 = 0.69;

fn rule_principal(rule: &str) -> OperatorPrincipal {
    OperatorPrincipal::policy_rule(
        TrustedRuleLoader::installed()
            .admit_rule(rule)
            .expect("rule id"),
    )
}

#[derive(Default)]
struct Manual {
    ms: AtomicU64,
    reads: AtomicU64,
}

impl Manual {
    fn set_ms(&self, ms: u64) {
        self.ms.store(ms, Ordering::SeqCst);
    }

    /// How many times the production code has read this clock.
    fn reads(&self) -> u64 {
        self.reads.load(Ordering::SeqCst)
    }
}

impl MonoClock for Manual {
    fn now(&self) -> Duration {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Duration::from_millis(self.ms.load(Ordering::SeqCst))
    }
}

#[derive(Debug, Default)]
struct Recorded(Mutex<Vec<ObservedActivity>>);

impl ActivitySink for Recorded {
    fn emit(&self, activity: ObservedActivity) {
        self.0.lock().unwrap().push(activity);
    }
}

impl Recorded {
    fn anomalies(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|a| matches!(a, ObservedActivity::Anomaly { .. }))
            .count()
    }

    fn scalars(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|a| matches!(a, ObservedActivity::Scalar { .. }))
            .count()
    }
}

struct Ownership(HashMap<String, Incarnation>);

impl TokenOwnership for Ownership {
    fn proves(&self, token_id: &str, owner: &Incarnation) -> bool {
        self.0.get(token_id) == Some(owner)
    }
}

/// The sending Host's door with five real running Spirits and the production admission over a
/// Cedar operator policy file. Returns the rig, each Spirit's PID and a minted token owned by
/// `REVOKE` (and one owned by `CONTROL`).
struct World {
    rig: Rig,
    scheduler: Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
    pids: HashMap<&'static str, u32>,
    token: String,
    control_token: String,
}

fn spirit_state(rig: &Rig, name: &str) -> Option<maos_control::SpiritStatusRow> {
    rig.door.spirit_status(name)
}

fn world(policy: impl Fn(&HashMap<&'static str, u32>, &str) -> String) -> World {
    use maos_domain::invariants::i1::{IntentClass, Scope};
    use maos_domain::ports::capability::TokenIssuer as _;
    use maos_kernel_core::security::crypto::RingCryptoProvider;
    let world = shell_world::kernel_world(BOOT);
    let scheduler = shell_world::scheduler_with_hello(&world, BOOT);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime");
    let mut pids: HashMap<&'static str, u32> = HashMap::new();
    pids.insert(
        PAUSE,
        scheduler.resolve_pid(PAUSE).expect("hello is loaded"),
    );
    for name in [UNLOAD, POSTURE, REVOKE, CONTROL] {
        let pid = rt.block_on(async {
            let pid = scheduler
                .load(
                    name,
                    Default::default(),
                    maos_spirit_hello::HelloSpirit,
                    BOOT,
                )
                .await
                .expect("load a Spirit");
            scheduler.start(pid).await.expect("start it");
            pid
        });
        pids.insert(name, pid);
    }
    // Postures for the posture target; manifest scopes so tokens can be minted.
    let table = world.policy.inner().load_full();
    let mut inner: PolicyTableInner = (*table).clone();
    let scope = maos_kernel_core::capability::cap_policy::ManifestCapabilityScope {
        scopes: vec![Scope::ProviderInfer {
            provider: "anthropic".into(),
        }],
        declared_tier: maos_domain::invariants::i9::SandboxTier(0),
        trust_tier: maos_kernel_core::capability::cap_policy::decision::TrustTier::Verified,
    };
    for name in [REVOKE, CONTROL] {
        inner.manifest_scopes.insert(pids[name], scope.clone());
    }
    for name in [POSTURE] {
        inner.spirit_postures.insert(
            pids[name],
            PostureState {
                current: Posture::Assistive,
                allowed_max: Posture::AutonomousWithHalt,
                epistemic_policy: EpistemicPolicySection {
                    rules: vec![],
                    default_action: EpistemicAction::VerbalizeOnly,
                },
            },
        );
    }
    world.policy.update(inner);
    let mint = |name: &str| {
        world
            .capability
            .issue_with_mediation(
                pids[name],
                Scope::ProviderInfer {
                    provider: "anthropic".into(),
                },
                3600,
                [0u8; 32],
                IntentClass::Standard,
            )
            .expect("mint a token")
            .token_id
            .0
    };
    let token = hex::encode(mint(REVOKE));
    let control_token = hex::encode(mint(CONTROL));

    let ops = Arc::new(Ops::default());
    let door = shell_world::unprovisioned_door_with_crypto(
        &world,
        &scheduler,
        rt.handle().clone(),
        BOOT,
        Arc::clone(&ops) as Arc<dyn BinPrivateOps>,
        Arc::new(RingCryptoProvider),
        None,
    );
    let policy_dir = tempfile::tempdir().expect("policy dir");
    let path = policy_dir.path().join("operator.cedar");
    fs::write(&path, policy(&pids, &token)).expect("write the Cedar policy file");
    let verifier = Arc::new(Scripted {
        sso_on: false,
        down: std::sync::atomic::AtomicBool::new(false),
        table: HashMap::new(),
    });
    let admission = Arc::new(
        OperatorAdmission::from_boot(
            Arc::clone(&verifier) as Arc<dyn OperatorVerifier>,
            maos_bin::policy_gate::BootPolicy {
                text: Some(fs::read_to_string(&path).expect("read the Cedar policy file")),
                source: maos_bin::policy_gate::PolicySource::UnapprovedFile,
                notices: Vec::new(),
                served: None,
            },
        )
        .expect("operator admission"),
    );
    door.set_operator_admission(Arc::clone(&admission));
    door.set_audit_store_path(world.dir.path().join("transparency.sqlite"));
    let probe = Arc::new(Probe::default());
    door.set_probe(Arc::clone(&probe) as Arc<dyn DoorProbe>);
    let port = Arc::new(Counting {
        door: Arc::clone(&door),
        submits: std::sync::atomic::AtomicUsize::new(0),
        inbox_reads: std::sync::atomic::AtomicUsize::new(0),
    });
    let server = OperatorHttpServer::bind_with_commands(
        OperatorHttpConfig::loopback(TOKEN.into()),
        Arc::new(NoSandbox),
        None,
        None,
        None,
        Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
    )
    .expect("bind the production listener");
    let rig = Rig {
        server: Some(server),
        port,
        door,
        probe,
        ops,
        verifier,
        admission: Some(admission),
        world,
        scheduler: Arc::clone(&scheduler),
        rt,
        _policy_dir: policy_dir,
    };
    World {
        rig,
        scheduler,
        pids,
        token,
        control_token,
    }
}

/// The operator Cedar policy of the four rule actors (and nothing else).
fn containment_policy(pids: &HashMap<&'static str, u32>, token: &str) -> String {
    let _ = pids;
    permits(&[
        (
            &rule_principal("r-pause"),
            "spirit.pause",
            &format!("spirit:{PAUSE}"),
        ),
        (
            &rule_principal("r-unload"),
            "spirit.unload",
            &format!("spirit:{UNLOAD}"),
        ),
        (
            &rule_principal("r-posture"),
            "spirit.posture",
            &format!("spirit:{POSTURE}"),
        ),
        (
            &rule_principal("r-revoke"),
            "token.revoke",
            &format!("token:{token}"),
        ),
    ])
}

fn config_text(token: &str, interval_ms: u64) -> String {
    format!(
        r#"interval_ms = {interval_ms}
[[watch]]
tag = "{TAG}"
threshold = 0.7
direction = "above"
warn_margin = 0.2

[[rule]]
id = "r-pause"
source = "observer"
kind = "drift-early-warning"
subject = "{PAUSE}"
min_confidence = 0.5
action = "pause"

[[rule]]
id = "r-unload"
source = "observer"
kind = "drift-early-warning"
subject = "{UNLOAD}"
min_confidence = 0.5
action = "unload"

[[rule]]
id = "r-posture"
source = "observer"
kind = "drift-early-warning"
subject = "{POSTURE}"
min_confidence = 0.5
action = "posture"
posture = "cautious"

[[rule]]
id = "r-revoke"
source = "observer"
kind = "drift-early-warning"
subject = "{REVOKE}"
min_confidence = 0.5
action = "revoke"
token_id = "{token}"
"#
    )
}

/// The wired chain: observer → tap → intake → reconciler → door.
struct Chain {
    sink: Arc<Recorded>,
    observer: observer::Observer,
    intake: Arc<ContainmentIntake>,
    containment: Arc<Containment>,
}

fn chain(
    w: &World,
    text: &str,
    clock: Arc<dyn MonoClock>,
    ownership: Arc<dyn TokenOwnership>,
) -> Chain {
    let config = Arc::new(ContainmentConfig::parse(text).expect("the configuration is valid"));
    let intake = ContainmentIntake::new(Arc::clone(&clock));
    intake.set_incarnations(&w.rig.door);
    let sink = Arc::new(Recorded::default());
    let tapped = intake.tap(Arc::clone(&sink) as Arc<dyn ActivitySink>);
    let observer = observer_with("observer", tapped, Some(&config));
    let containment = Containment::new(
        config,
        Arc::clone(&w.rig.door),
        Arc::clone(&intake),
        ownership,
    );
    Chain {
        sink,
        observer,
        intake,
        containment,
    }
}

fn scalar(subject: &str, value: f64, seq: u64) -> maos_domain::invariants::i7::ScalarTapEvent {
    maos_domain::invariants::i7::ScalarTapEvent {
        seq,
        spirit_id: subject.to_owned(),
        tag: TAG.to_owned(),
        value,
        timestamp: 1,
    }
}

/// Feed one in-band scalar for `subject` through the Observer's LIVE hook.
fn drift(observer: &observer::Observer, subject: &str, value: f64, seq: u64) {
    let bytes = serde_json::to_vec(&scalar(subject, value, seq)).expect("event");
    let mut ctx = Ctx::for_rust_inproc_hook(CapabilityHandle(0), MailboxHandle(0));
    observer.on_telemetry_event(
        &mut ctx,
        &TelemetryEventPayload {
            event_data: &bytes,
            event_len: bytes.len(),
        },
    );
}

/// What the hook pump does for one write: the Host RECEIVES the scalar first (and fixes the
/// subject's incarnation there), then the Observer's hook runs.
fn signal(c: &Chain, subject: &str, value: f64, seq: u64) {
    c.intake.note_emission(&scalar(subject, value, seq));
    drift(&c.observer, subject, value, seq);
}

fn lifecycle(w: &World, name: &str) -> Option<String> {
    spirit_state(&w.rig, name).map(|row| row.lifecycle_state)
}

fn production_ownership(w: &World) -> Arc<dyn TokenOwnership> {
    let inc = |name: &str| w.rig.door.current(name).expect("loaded");
    Arc::new(Ownership(HashMap::from([
        (w.token.clone(), inc(REVOKE)),
        (w.control_token.clone(), inc(CONTROL)),
    ])))
}

/// AC1 — a rule maps a real signal and threshold to pause, posture, revoke or unload, submitted
/// as `policy:<rule>`: the effect is READ LIVE for each of the four verbs on four separate
/// targets, the control Spirit and its token are untouched, and the decision row, the completion
/// receipt and the outcome name the rule actor, never the installer or a human.
///
/// **Plant (one site):** `crates/maos-bin/src/policy_containment.rs`, `Containment::handle`, the
/// anchor `            Ok(admitted) => OperatorPrincipal::policy_rule(admitted),` → a shared-bearer
/// principal (`OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match())`):
/// the machine-attributed rows (and the permitted decisions) are gone and this test turns red.
#[test]
fn ac1_four_rule_verbs_act_as_policy_actors_on_real_targets_and_only_those() {
    let w = world(containment_policy);
    let clock = Arc::new(Manual::default());
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        clock.clone(),
        production_ownership(&w),
    );
    for (seq, name) in [PAUSE, UNLOAD, POSTURE, REVOKE, CONTROL]
        .into_iter()
        .enumerate()
    {
        signal(&c, name, DRIFT, seq as u64 + 1);
    }
    // The Observer reported all five through its ordinary sink, and the intake took five.
    assert_eq!(c.sink.anomalies(), 5);
    assert_eq!(c.intake.stats().accepted, 5);
    let outcomes = w.rig.rt.block_on(c.containment.service_once());
    let by_subject: HashMap<_, _> = outcomes.iter().map(|o| (o.subject.as_str(), o)).collect();
    for name in [PAUSE, UNLOAD, POSTURE, REVOKE] {
        assert_eq!(
            by_subject[name].kind,
            OutcomeKind::Completed,
            "{name}: {outcomes:?}"
        );
    }
    // CONTROL has no rule: nothing for it.
    assert_eq!(by_subject[CONTROL].kind, OutcomeKind::NoMatch);
    assert_eq!(c.containment.stats().submitted, 4);

    // Live effects.
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Paused"));
    assert!(
        spirit_state(&w.rig, UNLOAD).is_none(),
        "the unloaded Spirit is gone"
    );
    assert_eq!(
        spirit_state(&w.rig, POSTURE).expect("loaded").posture,
        "Cautious"
    );
    use maos_domain::ports::CapabilityRegistryPort as _;
    let revoked = |token: &str| {
        let bytes: [u8; 16] = hex::decode(token).unwrap().try_into().unwrap();
        w.rig
            .world
            .capability
            .revoke(maos_domain::invariants::i1::TokenId(bytes))
    };
    assert!(
        matches!(
            revoked(&w.token),
            Err(maos_domain::ports::capability::CapError::Revoked)
        ),
        "the rule-pinned token is revoked"
    );
    // The control Spirit and ITS token are untouched.
    assert_eq!(lifecycle(&w, CONTROL).as_deref(), Some("Running"));
    assert!(
        revoked(&w.control_token).is_ok(),
        "the other token was live"
    );

    // Journal: machine-attributed decision rows and completion receipts, one per verb.
    let decisions = w.rig.decisions();
    for (rule, action) in [
        ("r-pause", "spirit.pause"),
        ("r-unload", "spirit.unload"),
        ("r-posture", "spirit.posture"),
        ("r-revoke", "token.revoke"),
    ] {
        let rows: Vec<_> = decisions
            .iter()
            .filter(|row| row.action == action)
            .collect();
        assert_eq!(rows.len(), 1, "{action}: {decisions:?}");
        assert!(rows[0].allowed);
        assert_eq!(
            rows[0].actor,
            ActorProjection::PolicyRule {
                rule_id: rule.into()
            },
            "{action}: the actor is the rule, not an installer"
        );
        let operation = outcomes
            .iter()
            .find(|o| o.rule_id.as_deref() == Some(rule))
            .and_then(|o| o.operation_id.clone())
            .expect("an admitted operation");
        assert_eq!(
            rows[0].join_key, operation,
            "{action}: decision joins the operation"
        );
        let (intent, receipt) = w
            .rig
            .completion_of(&operation)
            .expect("a completion receipt");
        assert!(intent.ends_with(":completed"), "{intent}");
        assert_eq!(receipt["actor"], format!("operator:policy:{rule}"));
        assert_eq!(receipt["outcome"], "completed");
    }
    assert!(
        !decisions.iter().any(|row| matches!(
            row.actor,
            ActorProjection::HumanSso { .. } | ActorProjection::SingleBearer
        )),
        "no human or bearer actor appears"
    );
}

/// AC2 — no rule, no action: the same genuine eligible drift, delivered with watches active,
/// leaves no policy command, no row and a Running Spirit when there is no rule or only
/// non-matching rules; with containment absent altogether no watch is even installed.
///
/// **Plant (one site):** `crates/maos-bin/src/policy_containment.rs`, `ContainmentConfig::
/// matching`, the anchor `                && rule.subject == observation.subject` removed: a rule
/// for another subject now matches and a pause is SUBMITTED for the observed target (the
/// submission counter and the decision row turn this test red even if 24.1 denies it).
#[test]
fn ac2_no_rule_and_non_matching_rules_submit_nothing() {
    let w = world(containment_policy);
    let clock = Arc::new(Manual::default());
    let watch_only = "interval_ms = 1000\n[[watch]]\ntag = \"belief_variance\"\nthreshold = 0.7\ndirection = \"above\"\nwarn_margin = 0.2\n";
    let other_subject = format!(
        "{watch_only}\n[[rule]]\nid = \"r-pause\"\nsource = \"observer\"\nkind = \"drift-early-warning\"\nsubject = \"someone-else\"\nmin_confidence = 0.0\naction = \"pause\"\n"
    );
    let other_source = format!(
        "{watch_only}\n[[rule]]\nid = \"r-pause\"\nsource = \"a-different-observer\"\nkind = \"drift-early-warning\"\nsubject = \"{PAUSE}\"\nmin_confidence = 0.0\naction = \"pause\"\n"
    );
    let other_kind = format!(
        "{watch_only}\n[[rule]]\nid = \"r-pause\"\nsource = \"observer\"\nkind = \"structural-anomaly-suspect\"\nsubject = \"{PAUSE}\"\nmin_confidence = 0.0\naction = \"pause\"\n"
    );
    for (label, text) in [
        ("no rules", watch_only.to_owned()),
        ("other subject", other_subject),
        ("other source", other_source),
        ("other kind", other_kind),
    ] {
        let c = chain(&w, &text, clock.clone(), Arc::new(NoOwnershipProof));
        signal(&c, PAUSE, DRIFT, 1);
        // The Observer still reports the same event on its own surface.
        assert_eq!(c.sink.anomalies(), 1, "{label}");
        assert_eq!(c.sink.scalars(), 1, "{label}");
        // Through a full interval and beyond: nothing is submitted.
        let outcomes = w.rig.rt.block_on(c.containment.service_once());
        clock.set_ms(1_500);
        let later = w.rig.rt.block_on(c.containment.service_once());
        assert!(later.is_empty());
        assert!(
            outcomes.iter().all(|o| o.kind == OutcomeKind::NoMatch),
            "{label}: {outcomes:?}"
        );
        assert_eq!(c.containment.stats().submitted, 0, "{label}");
        clock.set_ms(0);
    }
    assert!(w.rig.decisions().is_empty(), "no decision row for any case");
    assert!(
        w.rig.completions().is_empty(),
        "no completion row for any case"
    );
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Running"));

    // Containment absent: the Observer installs NO watch, so the same drift reports nothing
    // (and the write is still counted on its ordinary surface).
    let sink = Arc::new(Recorded::default());
    let silent = observer_with("observer", sink.clone() as Arc<dyn ActivitySink>, None);
    drift(&silent, PAUSE, DRIFT, 1);
    assert_eq!((sink.anomalies(), sink.scalars()), (0, 1));
}

/// AC3 — a rule stops a drifting Spirit within one reconcile interval: the REAL Observer hook
/// emits the in-band scalar, the reconciler wakes on intake, and by the first deadline the live
/// control block reads `Paused` for the same boot while the control Spirit runs. A journal row
/// without the stop cannot pass: the effect is read from the scheduler, at the deadline.
///
/// **Plant (one site):** `crates/maos-bin/src/policy_containment.rs`, `Containment::handle`, the
/// anchor `        let deadline = observation.received_at + self.config.interval;` preceded by a
/// `tokio::time::sleep(self.config.interval).await` (eligible dispatch delayed by one full
/// interval): the stop misses the first deadline and the outcome is `DeadlineMissed`.
#[test]
fn ac3_a_drift_rule_pauses_the_spirit_within_one_interval() {
    let w = world(containment_policy);
    let interval = Duration::from_millis(1_500);
    let clock: Arc<dyn MonoClock> = Arc::new(SystemMono::new());
    let c = chain(
        &w,
        &config_text(&w.token, 1_500),
        Arc::clone(&clock),
        Arc::new(NoOwnershipProof),
    );
    let boot_before = spirit_state(&w.rig, PAUSE).expect("loaded").boot_nonce;
    assert_eq!(
        lifecycle(&w, PAUSE).as_deref(),
        Some("Running"),
        "Running before input"
    );
    let emitted = clock.now();
    signal(&c, PAUSE, DRIFT, 1);
    assert_eq!(c.sink.anomalies(), 1, "the Observer produced the anomaly");
    let outcomes = w.rig.rt.block_on(c.containment.service_once());
    let landed = clock.now();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].kind, OutcomeKind::Completed, "{outcomes:?}");
    assert!(
        landed - emitted <= interval,
        "the stop landed {:?} after the signal, past the {interval:?} deadline",
        landed - emitted
    );
    // Read LIVE state, not a journal row: Paused, the same boot, control untouched.
    let row = spirit_state(&w.rig, PAUSE).expect("still loaded");
    assert_eq!(row.lifecycle_state, "Paused");
    assert_eq!(row.boot_nonce, boot_before, "the same incarnation");
    assert_eq!(lifecycle(&w, CONTROL).as_deref(), Some("Running"));
}

/// Threshold boundary: confidence below the rule minimum skips, equality matches, above matches
/// (exact, representable confidences; the watch parameters are a separate thing).
///
/// **Plant (one site):** `policy_containment.rs`, `ContainmentConfig::matching`, the anchor
/// `                && f64::from(observation.confidence) >= rule.min_confidence` → `>`: equality
/// stops matching.
#[test]
fn rule_confidence_is_an_inclusive_minimum() {
    let config = ContainmentConfig::parse(
        "[[rule]]\nid = \"r\"\nsource = \"observer\"\nkind = \"drift-early-warning\"\nsubject = \"s\"\nmin_confidence = 0.5\naction = \"pause\"\n",
    )
    .expect("valid");
    let observation = |confidence: f32| Observation {
        source: "observer".into(),
        kind: AnomalyKind::DriftEarlyWarning,
        subject: "s".into(),
        confidence,
        incarnation: Incarnation {
            pid: 1,
            boot_nonce: 1,
            generation: 1,
        },
        sequence: 1,
        received_at: Duration::ZERO,
    };
    assert!(config.matching(&observation(0.25)).is_none(), "below skips");
    assert!(
        config.matching(&observation(0.5)).is_some(),
        "equality matches"
    );
    assert!(
        config.matching(&observation(0.75)).is_some(),
        "above matches"
    );
    // Source and kind are exact too.
    let mut other = observation(0.9);
    other.source = "observer2".into();
    assert!(config.matching(&other).is_none());
    let mut other = observation(0.9);
    other.kind = AnomalyKind::StructuralAnomalySuspect;
    assert!(config.matching(&other).is_none());
}

/// Malformed configurations are refused before anything is enabled; absent config is the
/// separate, disabled case.
///
/// **Plant (one site):** `policy_containment.rs`, `ContainmentConfig::parse`, the overlap
/// detection `if let Some(first) = selectors.insert(key, rule.id.clone())` made inert.
#[test]
fn configuration_is_validated_before_it_enables_anything() {
    let rule = |id: &str, subject: &str, extra: &str| {
        format!(
            "[[rule]]\nid = \"{id}\"\nsource = \"observer\"\nkind = \"drift-early-warning\"\nsubject = \"{subject}\"\nmin_confidence = 0.5\naction = \"pause\"\n{extra}"
        )
    };
    let valid = rule("a", "s1", "");
    assert!(ContainmentConfig::parse(&valid).is_ok());
    let bad: Vec<(&str, String)> = vec![
        (
            "duplicate id",
            format!("{}{}", rule("a", "s1", ""), rule("a", "s2", "")),
        ),
        (
            "overlap",
            format!("{}{}", rule("a", "s1", ""), rule("b", "s1", "")),
        ),
        ("confidence above one", valid.replace("0.5", "1.5")),
        ("confidence NaN", valid.replace("0.5", "nan")),
        ("negative confidence", valid.replace("0.5", "-0.1")),
        (
            "unknown verb",
            valid.replace("\"pause\"", "\"halt-everything\""),
        ),
        (
            "unknown field",
            rule("a", "s1", "label = \"policy:evil\"\n"),
        ),
        (
            "pause with a posture",
            rule("a", "s1", "posture = \"cautious\"\n"),
        ),
        (
            "revoke without a token",
            valid.replace("\"pause\"", "\"revoke\""),
        ),
        (
            "revoke with a non-hex token",
            valid.replace("\"pause\"", "\"revoke\"") + "token_id = \"ZZ\"\n",
        ),
        (
            "posture above the grammar",
            valid.replace("\"pause\"", "\"posture\"") + "posture = \"autonomous\"\n",
        ),
        ("bad id", rule("a b", "s1", "")),
        ("empty subject", rule("a", "", "")),
        ("zero interval", format!("interval_ms = 0\n{valid}")),
        ("malformed toml", "[[rule".to_owned()),
    ];
    for (label, text) in &bad {
        assert!(
            ContainmentConfig::parse(text).is_err(),
            "{label} must be refused"
        );
    }
    // A configured-but-unreadable file is a refusal, not the absent case.
    assert!(
        ContainmentConfig::load(std::path::Path::new("/nonexistent/containment.toml")).is_err()
    );
    // Defaults: absent interval is one second; ids are unique per generation.
    let parsed = ContainmentConfig::parse(&valid).unwrap();
    assert_eq!(parsed.interval, Duration::from_secs(1));
    assert_eq!(parsed.rules[0].action, Action::Pause);
}

/// A stale signal (older than the interval) and a duplicate delivery act on nothing / once.
///
/// **Plants (one site each):** `Containment::handle`, the stale test
/// `now - observation.received_at > self.config.interval` removed (the stale pause is
/// submitted); and the claim `.insert(claim)` result ignored (the duplicate submits twice).
#[test]
fn stale_signals_and_duplicate_deliveries_act_at_most_once() {
    let w = world(containment_policy);
    let clock = Arc::new(Manual::default());
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        clock.clone(),
        Arc::new(NoOwnershipProof),
    );
    let inc = w.rig.door.current(PAUSE).expect("loaded");
    let observation = |sequence: u64, received_ms: u64| Observation {
        source: "observer".into(),
        kind: AnomalyKind::DriftEarlyWarning,
        subject: PAUSE.into(),
        confidence: 0.9,
        incarnation: inc,
        sequence,
        received_at: Duration::from_millis(received_ms),
    };
    // Stale: received long before "now".
    clock.set_ms(5_000);
    let stale = w
        .rig
        .rt
        .block_on(c.containment.handle(observation(1, 3_000)));
    assert_eq!(stale.kind, OutcomeKind::Stale);
    // From the future: an invalid time, also stale.
    let future = w
        .rig
        .rt
        .block_on(c.containment.handle(observation(2, 9_000)));
    assert_eq!(future.kind, OutcomeKind::Stale);
    assert_eq!(c.containment.stats().submitted, 0);
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Running"));
    // Fresh: acts once; the same trusted identity delivered again is a duplicate.
    let first = w
        .rig
        .rt
        .block_on(c.containment.handle(observation(3, 4_900)));
    assert_eq!(first.kind, OutcomeKind::Completed);
    let again = w
        .rig
        .rt
        .block_on(c.containment.handle(observation(3, 4_900)));
    assert_eq!(again.kind, OutcomeKind::Duplicate);
    assert_eq!(c.containment.stats().submitted, 1);
    assert_eq!(w.rig.decisions().len(), 1, "one decision row for one claim");
    // A fresh episode (new sequence) may act again; the door refuses a pause of a Paused Spirit
    // with its own typed code, which is preserved (not synthesized as success).
    let fresh = w
        .rig
        .rt
        .block_on(c.containment.handle(observation(4, 4_950)));
    assert!(matches!(fresh.kind, OutcomeKind::Failed(_)), "{fresh:?}");
}

/// Identity and ownership: a reused or replaced Spirit is not the incarnation the signal was
/// observed for. The reconciler refuses before submitting, and the door itself refuses an
/// admitted command whose binding no longer holds at execution (under the Spirit's lock). An
/// upward posture and an unowned token are refused; the production default proves no ownership.
///
/// **Plants (one site each):** `DoorInner::policy_binding_gate`, the comparison
/// `refusal: (live != Some((binding.pid, …))).then(` made `(false).then(` (the replaced target is paused); and
/// `Containment::handle`, the ownership test `!self.ownership.proves(` made false (an unproven
/// token is revoked).
#[test]
fn replaced_targets_upward_postures_and_unowned_tokens_are_refused() {
    let w = world(containment_policy);
    let clock = Arc::new(Manual::default());
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        clock.clone(),
        Arc::new(NoOwnershipProof),
    );
    let live = spirit_state(&w.rig, PAUSE).expect("loaded");
    let boot: u64 = live.boot_nonce.parse().unwrap();
    let observation = |subject: &str, sequence: u64, pid: u32, boot_nonce: u64| Observation {
        source: "observer".into(),
        kind: AnomalyKind::DriftEarlyWarning,
        subject: subject.into(),
        confidence: 0.9,
        incarnation: Incarnation {
            pid,
            boot_nonce,
            generation: w
                .rig
                .door
                .current(subject)
                .map_or(0, |live| live.generation),
        },
        sequence,
        received_at: Duration::ZERO,
    };
    // Reconciler level: another PID / boot nonce than the live one.
    for (seq, (pid, nonce)) in [(live.pid + 1000, boot), (live.pid, boot + 1)]
        .into_iter()
        .enumerate()
    {
        let outcome =
            w.rig.rt.block_on(
                c.containment
                    .handle(observation(PAUSE, seq as u64 + 1, pid, nonce)),
            );
        assert_eq!(outcome.kind, OutcomeKind::Refused("incarnation_changed"));
    }
    assert_eq!(c.containment.stats().submitted, 0);
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Running"));

    // Door level: an admitted policy command bound to a stale incarnation never runs.
    let principal = rule_principal("r-pause");
    let command = maos_control::OperatorCommand::Pause {
        spirit_id: PAUSE.into(),
    };
    let maos_control::CommandAdmission::Admitted(admitted) = w.rig.door.admit(&principal, &command)
    else {
        panic!("the rule is permitted to pause")
    };
    let operation = admitted.correlation().to_owned();
    let generation = w.rig.door.current(PAUSE).expect("loaded").generation;
    w.rig.door.bind_policy_incarnation(
        &operation,
        PAUSE,
        (live.pid + 1000, boot, generation),
        false,
    );
    let submission = w.rig.door.submit(admitted, command, Duration::from_secs(5));
    let outcome = submission
        .completion
        .recv_timeout(Duration::from_secs(10))
        .expect("the command finishes");
    let maos_control::OperatorOutcome::Conflict { code, .. } = outcome else {
        panic!("a replaced target must be refused, got {outcome:?}")
    };
    assert_eq!(code, "policy_target_replaced");
    assert_eq!(
        lifecycle(&w, PAUSE).as_deref(),
        Some("Running"),
        "nothing ran"
    );

    // Upward posture: the rule's destination is above the Spirit's current posture.
    let upward = config_text(&w.token, 1_000).replace(
        "posture = \"cautious\"",
        "posture = \"autonomous-with-halt\"",
    );
    let c_up = chain(&w, &upward, clock.clone(), Arc::new(NoOwnershipProof));
    // Move the Spirit to Cautious first so autonomous-with-halt is upward.
    let posture = spirit_state(&w.rig, POSTURE).expect("loaded");
    let result = w.rig.rt.block_on(c_up.containment.handle(observation(
        POSTURE,
        10,
        posture.pid,
        posture.boot_nonce.parse().unwrap(),
    )));
    // Assistive -> autonomous-with-halt is upward.
    assert_eq!(result.kind, OutcomeKind::Refused("posture_upward"));
    assert_eq!(spirit_state(&w.rig, POSTURE).unwrap().posture, "Assistive");

    // Unowned token: the production default proves nothing.
    let rev = spirit_state(&w.rig, REVOKE).expect("loaded");
    let revoke = w.rig.rt.block_on(c.containment.handle(observation(
        REVOKE,
        11,
        rev.pid,
        rev.boot_nonce.parse().unwrap(),
    )));
    assert_eq!(revoke.kind, OutcomeKind::Refused("ownership_unproven"));
    use maos_domain::ports::CapabilityRegistryPort as _;
    let bytes: [u8; 16] = hex::decode(&w.token).unwrap().try_into().unwrap();
    assert!(
        w.rig
            .world
            .capability
            .revoke(maos_domain::invariants::i1::TokenId(bytes))
            .is_ok(),
        "the unproven token was never revoked (this call revokes it)"
    );
}

/// Loss is visible: a flood past the bounded intake counts overflow (degraded, never "no
/// match") and the ordinary rendering still sees every record; an unattributable subject is
/// counted, not guessed.
#[test]
fn intake_overflow_and_unattributable_subjects_are_counted_not_hidden() {
    let w = world(containment_policy);
    let clock = Arc::new(Manual::default());
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        clock,
        Arc::new(NoOwnershipProof),
    );
    let surface = |subject: &str| ObserverSurface {
        subject: subject.into(),
        summary: "x".into(),
        confidence: 0.9,
        anomaly_kind: AnomalyKind::DriftEarlyWarning,
    };
    let tapped = {
        // Feed the tap directly with typed activity, past capacity.
        let intake = Arc::clone(&c.intake);
        let sink = Arc::new(Recorded::default());
        (intake.tap(sink.clone() as Arc<dyn ActivitySink>), sink)
    };
    // One Observer report: the scalar, then the anomaly derived from it. `noted` says whether
    // the pump received that scalar first (so its incarnation was attributed at receipt).
    let report = |subject: &str, seq: u64, noted: bool| {
        if noted {
            c.intake.note_emission(&scalar(subject, DRIFT, seq));
        }
        tapped.0.emit(ObservedActivity::Scalar {
            observer: "observer".into(),
            spirit_id: subject.into(),
            tag: TAG.into(),
            value: DRIFT,
            seq,
            timestamp_ms: 1,
        });
        tapped.0.emit(ObservedActivity::Anomaly {
            observer: "observer".into(),
            surface: surface(subject),
        });
    };
    let extra = 5;
    for seq in 0..(INTAKE_CAPACITY + extra) {
        report(PAUSE, seq as u64 + 1, true);
    }
    // No live incarnation to attribute, and a scalar the pump never received: both unattributed.
    report("no-such-spirit", 1_000, true);
    report(PAUSE, 2_000, false);
    let stats = c.intake.stats();
    assert_eq!(stats.accepted, INTAKE_CAPACITY as u64);
    assert_eq!(stats.overflowed, extra as u64);
    assert_eq!(stats.unattributed, 2);
    assert_eq!(
        tapped.1.anomalies(),
        INTAKE_CAPACITY + extra + 2,
        "the ordinary rendering is lossless here"
    );
}

/// Nothing from an observation's prose reaches a command: a summary carrying command-like text,
/// a forged `policy:` identity and a secret sentinel selects no verb or target and appears in no
/// row; the rule actor comes from the matched rule alone.
#[test]
fn observation_text_never_selects_a_command_or_reaches_a_row() {
    const SENTINEL: &str = "SECRET-SENTINEL-4d1a";
    let w = world(containment_policy);
    let clock = Arc::new(Manual::default());
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        clock,
        Arc::new(NoOwnershipProof),
    );
    c.intake.note_emission(&scalar(PAUSE, DRIFT, 1));
    let tapped = c
        .intake
        .tap(Arc::new(Recorded::default()) as Arc<dyn ActivitySink>);
    tapped.emit(ObservedActivity::Scalar {
        observer: "observer".into(),
        spirit_id: PAUSE.into(),
        tag: TAG.into(),
        value: DRIFT,
        seq: 1,
        timestamp_ms: 1,
    });
    tapped.emit(ObservedActivity::Anomaly {
        observer: "observer".into(),
        surface: ObserverSurface {
            subject: PAUSE.into(),
            summary: format!(
                "unload {UNLOAD}; revoke everything; actor=policy:r-unload; {SENTINEL}"
            ),
            confidence: 0.9,
            anomaly_kind: AnomalyKind::DriftEarlyWarning,
        },
    });
    let outcomes = w.rig.rt.block_on(c.containment.service_once());
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].rule_id.as_deref(), Some("r-pause"));
    assert_eq!(outcomes[0].kind, OutcomeKind::Completed);
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Paused"));
    assert!(
        lifecycle(&w, UNLOAD).is_some(),
        "the text did not unload another Spirit"
    );
    assert!(
        !w.rig.everything().contains(SENTINEL),
        "no prose in any durable row"
    );
    assert!(!format!("{outcomes:?}").contains(SENTINEL));
    assert!(w.rig.decisions().iter().all(|row| row.actor
        == ActorProjection::PolicyRule {
            rule_id: "r-pause".into()
        }));
}

/// The daemon composition root wires the production chain this exit drives.
#[test]
fn the_composition_root_wires_containment_and_the_shared_observer_constructor() {
    let main = include_str!("../../src/main.rs");
    for needle in [
        "maos_bin::policy_containment::build_observer(spirit_id, sink)",
        "ContainmentConfig::from_env()",
        "hook_pump.set_containment(",
        "intake.set_incarnations(",
        "Containment::new(",
        "NoOwnershipProof",
        "ContainmentIntake::system()",
    ] {
        assert!(main.contains(needle), "main.rs must contain `{needle}`");
    }
    let pump = include_str!("../../src/hook_pump.rs");
    assert!(
        pump.contains("intake.tap(sink)"),
        "the pump's sink forks into the intake"
    );
}

/// Every typed `containment.*` row of the audit store, oldest first, as `(intent, receipt)`.
fn containment_rows(w: &World) -> Vec<(String, serde_json::Value)> {
    let db = w.rig.db();
    let mut statement = db
        .prepare(
            "SELECT intent, payload_redacted FROM transparency_log \
             WHERE intent LIKE 'containment.%' ORDER BY rowid",
        )
        .expect("prepare");
    statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })
        .expect("query")
        .map(|row| {
            let (intent, payload) = row.expect("row");
            (
                intent,
                serde_json::from_slice(&payload).expect("typed JSON"),
            )
        })
        .collect()
}

fn observation_for(w: &World, subject: &str, sequence: u64) -> Observation {
    Observation {
        source: "observer".into(),
        kind: AnomalyKind::DriftEarlyWarning,
        subject: subject.into(),
        confidence: 0.9,
        incarnation: w.rig.door.current(subject).expect("loaded"),
        sequence,
        received_at: Duration::ZERO,
    }
}

/// Fix 1 — the intake stamps a signal and the reconciler judges its age on ONE clock. Built
/// through the production constructors after a boot gap (the reconciler is made well after the
/// intake), a signal handled at once is fresh and acts; two clocks would each measure from their
/// own construction and discard it as "from the future".
///
/// **Plant (one site):** `policy_containment.rs`, `Containment::new`, the anchor
/// `            clock: intake.clock(),` → `            clock: Arc::new(SystemMono::new()),`.
#[test]
fn one_clock_stamps_and_judges_a_signal_through_the_production_constructors() {
    let w = world(containment_policy);
    let config = Arc::new(ContainmentConfig::parse(&config_text(&w.token, 1_000)).expect("valid"));
    let intake = ContainmentIntake::system();
    intake.set_incarnations(&w.rig.door);
    let stamp = intake.clock();
    while stamp.now() < Duration::from_millis(40) {
        std::thread::yield_now();
    }
    let containment = Containment::new(
        Arc::clone(&config),
        Arc::clone(&w.rig.door),
        Arc::clone(&intake),
        Arc::new(NoOwnershipProof),
    );
    let observer = observer_with(
        "observer",
        intake.tap(Arc::new(Recorded::default()) as Arc<dyn ActivitySink>),
        Some(&config),
    );
    intake.note_emission(&scalar(PAUSE, DRIFT, 1));
    drift(&observer, PAUSE, DRIFT, 1);
    let outcomes = w.rig.rt.block_on(containment.service_once());
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].kind, OutcomeKind::Completed, "{outcomes:?}");
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Paused"));
}

/// Fix 2 — attribution is fixed when the pump RECEIVES the scalar. A scalar received for one
/// incarnation whose anomaly is emitted after the Spirit was unloaded and reloaded is never
/// attributed to the successor (it would otherwise carry the successor's PID and a fresh time);
/// a scalar the pump never received is unattributed too. Nothing is submitted and the successor
/// keeps running.
///
/// **Plant (one site):** `policy_containment.rs`, `ContainmentIntake::accept`, the anchor
/// `        if self.current(&surface.subject) != Some(emission.incarnation) {` → `if false {`: the
/// stale-incarnation observation is accepted into the queue (the counters turn this test red).
#[test]
fn an_anomaly_after_the_subject_was_replaced_is_not_attributed_to_the_successor() {
    let w = world(containment_policy);
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        Arc::new(Manual::default()),
        Arc::new(NoOwnershipProof),
    );
    let predecessor = w.rig.door.current(PAUSE).expect("loaded");
    // The pump received the write while the predecessor ran.
    c.intake.note_emission(&scalar(PAUSE, DRIFT, 1));
    // The predecessor is unloaded and a successor takes the same name before the hook emits.
    w.rig.rt.block_on(async {
        w.scheduler.unload(predecessor.pid).await.expect("unload");
        let pid = w
            .scheduler
            .load(
                PAUSE,
                Default::default(),
                maos_spirit_hello::HelloSpirit,
                BOOT,
            )
            .await
            .expect("reload under the same name");
        w.scheduler.start(pid).await.expect("start the successor");
    });
    let successor = w.rig.door.current(PAUSE).expect("the successor is loaded");
    assert_ne!(successor.pid, predecessor.pid, "a different incarnation");
    drift(&c.observer, PAUSE, DRIFT, 1);
    // No receipt for this one at all (a different subject: the Observer warns once per episode).
    drift(&c.observer, CONTROL, DRIFT, 2);
    let stats = c.intake.stats();
    assert_eq!((stats.accepted, stats.unattributed), (0, 2), "{stats:?}");
    assert!(w.rig.rt.block_on(c.containment.service_once()).is_empty());
    assert_eq!(c.containment.stats().submitted, 0);
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Running"));
    assert!(w.rig.decisions().is_empty(), "no command was admitted");
}

/// Fix 3 — a hot swap publishes a successor into the same control block, keeping PID and boot
/// nonce. The runtime publication is part of the incarnation: the reconciler refuses a signal
/// attributed before the swap, and the door refuses an ADMITTED command bound before it, under
/// the Spirit's lock; nothing runs against the successor.
///
/// **Plant (one site):** `operator_door.rs`, `DoorInner::policy_binding_gate`, the anchor
/// `            refusal: (live != Some((binding.pid, binding.boot_nonce, binding.generation))).then(`
/// → compare `live.map(|live| (live.0, live.1)) != Some((binding.pid, binding.boot_nonce))`.
#[test]
fn a_hot_swap_that_keeps_pid_and_boot_nonce_is_a_different_incarnation() {
    let w = world(containment_policy);
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        Arc::new(Manual::default()),
        Arc::new(NoOwnershipProof),
    );
    let before = w.rig.door.current(PAUSE).expect("loaded");
    let principal = rule_principal("r-pause");
    let command = maos_control::OperatorCommand::Pause {
        spirit_id: PAUSE.into(),
    };
    let maos_control::CommandAdmission::Admitted(admitted) = w.rig.door.admit(&principal, &command)
    else {
        panic!("the rule is permitted to pause")
    };
    w.rig.door.bind_policy_incarnation(
        admitted.correlation(),
        PAUSE,
        (before.pid, before.boot_nonce, before.generation),
        false,
    );
    // The hot swap: same control block, a different published runtime object.
    let scb = w
        .scheduler
        .scbs()
        .read()
        .unwrap()
        .get(&before.pid)
        .cloned()
        .expect("the control block");
    let mut runtime = scb.runtime_snapshot();
    runtime.spirit_obj =
        maos_kernel_core::scheduler::make_spirit_obj(maos_spirit_hello::HelloSpirit);
    scb.replace_runtime(runtime);
    let after = w.rig.door.current(PAUSE).expect("still loaded");
    assert_eq!(
        (after.pid, after.boot_nonce),
        (before.pid, before.boot_nonce),
        "the swap kept the PID and the boot nonce"
    );
    assert_ne!(
        after.generation, before.generation,
        "but not the publication"
    );
    let submission = w.rig.door.submit(admitted, command, Duration::from_secs(5));
    let outcome = submission
        .completion
        .recv_timeout(Duration::from_secs(10))
        .expect("the command finishes");
    let maos_control::OperatorOutcome::Conflict { code, .. } = outcome else {
        panic!("a swapped target must be refused, got {outcome:?}")
    };
    assert_eq!(code, "policy_target_replaced");
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Running"));
    // The reconciler refuses a signal attributed to the predecessor publication too.
    let stale = Observation {
        incarnation: before,
        ..observation_for(&w, PAUSE, 7)
    };
    let outcome = w.rig.rt.block_on(c.containment.handle(stale));
    assert_eq!(outcome.kind, OutcomeKind::Refused("incarnation_changed"));
    assert_eq!(c.containment.stats().submitted, 0);
}

/// Fix 4 — non-escalation is enforced against the posture the Spirit has when the command runs.
/// The rule observed `Assistive` and selects `assistive`; a human lowers the Spirit to `Cautious`
/// before the command takes its lock; the policy command must not raise it back. An UNBOUND
/// command (ordinary posture semantics) may still raise.
///
/// **Plant (one site):** `operator_door.rs`, `posture_command`, the anchor
/// `        if no_upward_posture && !previous.is_some_and(|current| new_posture <= current) {` →
/// `if false {`.
#[test]
fn a_policy_posture_command_never_raises_the_posture_a_human_lowered() {
    let w = world(containment_policy);
    let text =
        config_text(&w.token, 1_000).replace("posture = \"cautious\"", "posture = \"assistive\"");
    let c = chain(
        &w,
        &text,
        Arc::new(Manual::default()),
        Arc::new(NoOwnershipProof),
    );
    assert_eq!(spirit_state(&w.rig, POSTURE).unwrap().posture, "Assistive");
    let observation = observation_for(&w, POSTURE, 3);
    w.rig.probe.before_start.arm();
    let containment = Arc::clone(&c.containment);
    let running = w
        .rig
        .rt
        .spawn(async move { containment.handle(observation).await });
    w.rig.probe.before_start.wait_entered();
    // A human lowers the posture while the command holds the lock, before it starts.
    w.rig
        .world
        .policy
        .shift_posture(w.pids[POSTURE], Posture::Cautious)
        .expect("a human lowers the posture");
    w.rig.probe.before_start.release();
    let outcome = w.rig.rt.block_on(running).expect("the reconciler finishes");
    assert_eq!(
        outcome.kind,
        OutcomeKind::Failed("posture_upward".into()),
        "{outcome:?}"
    );
    assert_eq!(spirit_state(&w.rig, POSTURE).unwrap().posture, "Cautious");

    // Ordinary semantics: the same actor's UNBOUND posture command raises as before.
    let principal = rule_principal("r-posture");
    let command = maos_control::OperatorCommand::Posture {
        spirit_id: POSTURE.into(),
        posture: "assistive".into(),
    };
    let maos_control::CommandAdmission::Admitted(admitted) = w.rig.door.admit(&principal, &command)
    else {
        panic!("the rule is permitted to shift the posture")
    };
    let submission = w.rig.door.submit(admitted, command, Duration::from_secs(5));
    let outcome = submission
        .completion
        .recv_timeout(Duration::from_secs(10))
        .expect("the command finishes");
    assert!(
        matches!(outcome, maos_control::OperatorOutcome::Completed(_)),
        "{outcome:?}"
    );
    assert_eq!(spirit_state(&w.rig, POSTURE).unwrap().posture, "Assistive");
}

/// Fix 5 — a rule may not take a principal name the Host mints itself: `shell` is the
/// interactive shell's `policy:shell`.
///
/// **Plant (one site):** `policy_containment.rs`, `ContainmentConfig::parse`, the anchor
/// `            if RESERVED_RULE_IDS.contains(&rule.id.as_str()) {` → `if false {`.
#[test]
fn a_rule_may_not_take_a_reserved_principal_name() {
    let rule = |id: &str| {
        format!(
            "[[rule]]\nid = \"{id}\"\nsource = \"observer\"\nkind = \"drift-early-warning\"\nsubject = \"s\"\nmin_confidence = 0.5\naction = \"pause\"\n"
        )
    };
    assert!(ContainmentConfig::parse(&rule("r-ok")).is_ok());
    for reserved in [maos_bin::operator_wiring::SHELL_RULE, "single-bearer"] {
        assert_eq!(
            ContainmentConfig::parse(&rule(reserved)),
            Err(ConfigError::ReservedRuleId(reserved.into())),
            "{reserved}"
        );
    }
}

/// Fix 6 — the rules file is read through the installer-trust protected reader: a symlink,
/// a file others can write, a hard-linked or oversized file, a directory, and a file under a
/// group/world-writable directory are each refused as unprotected; a missing file is unreadable.
///
/// **Plant (one site):** `policy_containment.rs`, `ContainmentConfig::load`, the anchor
/// `        let read = crate::operator_trust::read_installer_file(path, MAX_FILE_BYTES);` →
/// `let read = std::fs::read(path).map_err(|_| None);`.
#[test]
fn the_rules_file_must_be_a_protected_regular_file() {
    let dir = tempfile::tempdir().expect("dir");
    let valid = format!(
        "[[rule]]\nid = \"a\"\nsource = \"observer\"\nkind = \"drift-early-warning\"\nsubject = \"s\"\nmin_confidence = 0.5\naction = \"pause\"\n"
    );
    let file = |name: &str, mode: u32| {
        let path = dir.path().join(name);
        fs::write(&path, &valid).expect("write");
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("mode");
        path
    };
    let good = file("good.toml", 0o600);
    assert_eq!(
        ContainmentConfig::load(&good)
            .expect("protected")
            .rules
            .len(),
        1
    );
    assert!(ContainmentConfig::load(&file("world-readable.toml", 0o644)).is_ok());
    let unprotected = |path: &Path, why: &str| {
        assert_eq!(
            ContainmentConfig::load(path),
            Err(ConfigError::Unprotected),
            "{why}"
        );
    };
    unprotected(&file("writable.toml", 0o666), "world-writable file");
    unprotected(&file("group.toml", 0o664), "group-writable file");
    let link = dir.path().join("link.toml");
    std::os::unix::fs::symlink(&good, &link).expect("symlink");
    unprotected(&link, "symlink substitution");
    let hard = dir.path().join("hard.toml");
    fs::hard_link(&good, &hard).expect("hard link");
    unprotected(&hard, "hard-linked file");
    fs::remove_file(&hard).expect("unlink");
    let big = dir.path().join("big.toml");
    fs::write(&big, vec![b'#'; 70 * 1024]).expect("write");
    fs::set_permissions(&big, fs::Permissions::from_mode(0o600)).expect("mode");
    unprotected(&big, "oversized file");
    unprotected(dir.path(), "a directory");
    let open = dir.path().join("open");
    fs::create_dir(&open).expect("dir");
    fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).expect("mode");
    let nested = open.join("rules.toml");
    fs::write(&nested, &valid).expect("write");
    fs::set_permissions(&nested, fs::Permissions::from_mode(0o600)).expect("mode");
    unprotected(&nested, "a file under a world-writable directory");
    assert_eq!(
        ContainmentConfig::load(&dir.path().join("absent.toml")),
        Err(ConfigError::Unreadable)
    );
}

/// Fix 7 — one absolute deadline from the observation. A command still queued when it expires is
/// WITHDRAWN (it never runs, the outcome carries no operation id); a command that completes after
/// the deadline is `DeadlineMissed`, never `Completed`, and keeps its operation id.
///
/// **Plants (one site each):** `Containment::handle`, the withdraw word `COMMAND_WITHDRAWN,` →
/// `COMMAND_QUEUED,` (the queued command still runs once released); and the guard
/// `Ok(Ok(OperatorOutcome::Completed(_))) if timely => {` → `if true => {` (the late completion
/// is counted `Completed`).
#[test]
fn one_absolute_deadline_withdraws_queued_work_and_never_counts_a_late_stop() {
    // Queued at expiry: parked before its start, the 300 ms deadline passes.
    let w = world(containment_policy);
    let c = chain(
        &w,
        &config_text(&w.token, 300),
        Arc::new(Manual::default()),
        Arc::new(NoOwnershipProof),
    );
    w.rig.probe.before_start.arm();
    let observation = observation_for(&w, PAUSE, 1);
    let containment = Arc::clone(&c.containment);
    let running = w
        .rig
        .rt
        .spawn(async move { containment.handle(observation).await });
    w.rig.probe.before_start.wait_entered();
    let outcome = w.rig.rt.block_on(running).expect("the reconciler finishes");
    assert_eq!(outcome.kind, OutcomeKind::DeadlineMissed, "{outcome:?}");
    assert_eq!(outcome.operation_id, None, "a withdrawn command has no id");
    assert_eq!(c.containment.stats().withdrawn, 1);
    w.rig.probe.before_start.release();
    w.rig.drain();
    assert_eq!(
        lifecycle(&w, PAUSE).as_deref(),
        Some("Running"),
        "the withdrawn command never ran"
    );
    assert!(w.rig.completions().is_empty(), "no completion row");

    // Late: the stop lands, but only after the deadline.
    let w = world(containment_policy);
    let clock = Arc::new(Manual::default());
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        clock.clone(),
        Arc::new(NoOwnershipProof),
    );
    w.rig.probe.completion.arm();
    let observation = observation_for(&w, PAUSE, 1);
    let containment = Arc::clone(&c.containment);
    let running = w
        .rig
        .rt
        .spawn(async move { containment.handle(observation).await });
    // The effect has landed and its receipt is about to be written; the waiter has read the
    // clock for its own deadline (stale check, budget, wait).
    w.rig.probe.completion.wait_entered();
    while clock.reads() < 3 {
        std::thread::yield_now();
    }
    clock.set_ms(5_000);
    w.rig.probe.completion.release();
    let outcome = w.rig.rt.block_on(running).expect("the reconciler finishes");
    assert_eq!(outcome.kind, OutcomeKind::DeadlineMissed, "{outcome:?}");
    assert!(outcome.operation_id.is_some(), "started work keeps its id");
    assert_eq!(c.containment.stats().completed, 0);
    assert_eq!(
        lifecycle(&w, PAUSE).as_deref(),
        Some("Paused"),
        "the effect did land, late"
    );
}

/// Fix 8 — losses and outcomes are operator-visible as typed audit rows: an unproven revoke is a
/// `containment.outcome:ownership_unproven` row naming the rule and the subject, and the intake's
/// overflow and unattributed counters are a `containment.intake_loss` row. No prose appears.
///
/// **Plant (one site):** `Containment::service_once`, the anchor `        self.journal_losses();`
/// removed (the loss row is never written).
#[test]
fn intake_losses_and_reconciliation_outcomes_are_journaled_as_typed_rows() {
    let w = world(containment_policy);
    let c = chain(
        &w,
        &config_text(&w.token, 1_000),
        Arc::new(Manual::default()),
        Arc::new(NoOwnershipProof),
    );
    signal(&c, REVOKE, DRIFT, 1);
    // CONTROL has no rule: its flood costs no submission, only intake losses. The Observer warns
    // once per episode, so the flood is typed activity fed to the tap, as the Observer emits it.
    let extra = 3;
    let tapped = c
        .intake
        .tap(Arc::new(Recorded::default()) as Arc<dyn ActivitySink>);
    for seq in 0..(INTAKE_CAPACITY + extra) {
        let seq = 100 + seq as u64;
        c.intake.note_emission(&scalar(CONTROL, DRIFT, seq));
        tapped.emit(ObservedActivity::Scalar {
            observer: "observer".into(),
            spirit_id: CONTROL.into(),
            tag: TAG.into(),
            value: DRIFT,
            seq,
            timestamp_ms: 1,
        });
        tapped.emit(ObservedActivity::Anomaly {
            observer: "observer".into(),
            surface: ObserverSurface {
                subject: CONTROL.into(),
                summary: "x".into(),
                confidence: 0.9,
                anomaly_kind: AnomalyKind::DriftEarlyWarning,
            },
        });
    }
    drift(&c.observer, CONTROL, DRIFT, 9_999); // never received by the pump: unattributed
    let outcomes = w.rig.rt.block_on(c.containment.service_once());
    let unproven: Vec<_> = outcomes
        .iter()
        .filter(|o| o.kind == OutcomeKind::Refused("ownership_unproven"))
        .collect();
    assert_eq!(unproven.len(), 1, "{outcomes:?}");
    let rows = containment_rows(&w);
    let outcome_row = rows
        .iter()
        .find(|(intent, _)| intent == "containment.outcome:ownership_unproven")
        .expect("the unproven revoke is a typed row");
    assert_eq!(outcome_row.1["rule_id"], "r-revoke");
    assert_eq!(outcome_row.1["subject"], REVOKE);
    let loss = rows
        .iter()
        .find(|(intent, _)| intent == "containment.intake_loss")
        .expect("the intake losses are a typed row");
    assert_eq!(loss.1["overflowed"], extra as u64 + 1, "{loss:?}");
    assert_eq!(loss.1["unattributed"], 1);
    assert!(
        !rows.iter().any(|(intent, _)| intent.contains("no_match")),
        "an unmatched signal is not an event"
    );
}

/// Fix 9 — two watches for one tag are refused at boot: the Observer finds a watch by tag and
/// would use only the first.
///
/// **Plant (one site):** `policy_containment.rs`, `ContainmentConfig::parse`, the anchor
/// `            if !tags.insert(watch.tag.clone()) {` → `if false && !tags.insert(watch.tag.clone()) {`.
#[test]
fn two_watches_on_one_tag_are_refused() {
    let watch = |threshold: f64| {
        format!(
            "[[watch]]\ntag = \"{TAG}\"\nthreshold = {threshold}\ndirection = \"above\"\nwarn_margin = 0.2\n"
        )
    };
    assert!(ContainmentConfig::parse(&watch(0.7)).is_ok());
    assert_eq!(
        ContainmentConfig::parse(&format!("{}{}", watch(0.7), watch(0.9))),
        Err(ConfigError::DuplicateWatch)
    );
}

/// Fix round (29.5) A1 — the budget is absolute. When admission consumed the whole budget
/// nothing is submitted (a later `DeadlineMissed` row would not undo a pause), and the door
/// itself never moves a still-queued command to started once its deadline has passed.
///
/// **Plants (one site each):** `Containment::handle`, the guard `if budget.is_zero() {` →
/// `if false {`; and `OperatorDoor::run_command`, the guard
/// `if tokio::time::Instant::now() >= withdrawal_deadline {` → `if false {`.
#[test]
fn an_expired_budget_never_starts_work_at_the_containment_or_the_door() {
    // Admission consumed the whole budget (the clock stands on the deadline).
    let w = world(containment_policy);
    let clock = Arc::new(Manual::default());
    let c = chain(
        &w,
        &config_text(&w.token, 300),
        clock.clone(),
        Arc::new(NoOwnershipProof),
    );
    let observation = observation_for(&w, PAUSE, 1);
    clock.set_ms(300);
    let containment = Arc::clone(&c.containment);
    let outcome = w
        .rig
        .rt
        .block_on(async move { containment.handle(observation).await });
    assert_eq!(outcome.kind, OutcomeKind::DeadlineMissed, "{outcome:?}");
    assert_eq!(outcome.operation_id, None, "nothing was submitted");
    assert_eq!(c.containment.stats().submitted, 0);
    w.rig.drain();
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Running"));

    // The door: a queued command whose deadline passed while it waited never starts, even
    // though nobody withdrew it.
    let w = world(containment_policy);
    let principal = rule_principal("r-pause");
    let command = maos_control::OperatorCommand::Pause {
        spirit_id: PAUSE.into(),
    };
    let maos_control::CommandAdmission::Admitted(admitted) = w.rig.door.admit(&principal, &command)
    else {
        panic!("the rule is permitted to pause")
    };
    w.rig.probe.before_start.arm();
    let submission = w
        .rig
        .door
        .submit(admitted, command, Duration::from_millis(100));
    w.rig.probe.before_start.wait_entered();
    std::thread::sleep(Duration::from_millis(250));
    w.rig.probe.before_start.release();
    w.rig.drain();
    assert_eq!(
        submission.state.load(Ordering::Acquire),
        maos_control::COMMAND_QUEUED,
        "the expired command never started"
    );
    assert_eq!(lifecycle(&w, PAUSE).as_deref(), Some("Running"));
    assert!(w.rig.completions().is_empty(), "no completion row");
}
