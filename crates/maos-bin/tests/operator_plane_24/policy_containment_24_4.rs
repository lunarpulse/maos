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
    observer_with, Action, Containment, ContainmentConfig, ContainmentIntake, Incarnation,
    IncarnationSource, MonoClock, NoOwnershipProof, Observation, OutcomeKind, SystemMono,
    TokenOwnership, INTAKE_CAPACITY,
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
struct Manual(AtomicU64);

impl Manual {
    fn set_ms(&self, ms: u64) {
        self.0.store(ms, Ordering::SeqCst);
    }
}

impl MonoClock for Manual {
    fn now(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::SeqCst))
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
        OperatorAdmission::from_policy_file(
            Arc::clone(&verifier) as Arc<dyn OperatorVerifier>,
            Some(&path),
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
        rt,
        _policy_dir: policy_dir,
    };
    World {
        rig,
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
    intake.set_incarnations(Arc::clone(&w.rig.door) as Arc<dyn IncarnationSource>);
    let sink = Arc::new(Recorded::default());
    let tapped = intake.tap(Arc::clone(&sink) as Arc<dyn ActivitySink>);
    let observer = observer_with("observer", tapped, Some(&config));
    let containment = Containment::new(
        config,
        Arc::clone(&w.rig.door),
        Arc::clone(&intake),
        clock,
        ownership,
    );
    Chain {
        sink,
        observer,
        intake,
        containment,
    }
}

/// Feed one in-band scalar for `subject` through the Observer's LIVE hook.
fn drift(observer: &observer::Observer, subject: &str, value: f64, seq: u64) {
    let event = maos_domain::invariants::i7::ScalarTapEvent {
        seq,
        spirit_id: subject.to_owned(),
        tag: TAG.to_owned(),
        value,
        timestamp: 1,
    };
    let bytes = serde_json::to_vec(&event).expect("event");
    let mut ctx = Ctx::for_rust_inproc_hook(CapabilityHandle(0), MailboxHandle(0));
    observer.on_telemetry_event(
        &mut ctx,
        &TelemetryEventPayload {
            event_data: &bytes,
            event_len: bytes.len(),
        },
    );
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
        drift(&c.observer, name, DRIFT, seq as u64 + 1);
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
        drift(&c.observer, PAUSE, DRIFT, 1);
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
    drift(&c.observer, PAUSE, DRIFT, 1);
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
    let inc = spirit_state(&w.rig, PAUSE).expect("loaded");
    let observation = |sequence: u64, received_ms: u64| Observation {
        source: "observer".into(),
        kind: AnomalyKind::DriftEarlyWarning,
        subject: PAUSE.into(),
        confidence: 0.9,
        incarnation: Incarnation {
            pid: inc.pid,
            boot_nonce: inc.boot_nonce.parse().unwrap(),
        },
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
/// **Plants (one site each):** `OperatorDoor::policy_binding_refusal`, the comparison
/// `if live == Some((pid, boot)) {` forced true (the replaced target is paused); and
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
        incarnation: Incarnation { pid, boot_nonce },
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
    w.rig
        .door
        .bind_policy_incarnation(&operation, PAUSE, live.pid + 1000, boot);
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
    let extra = 5;
    for _ in 0..(INTAKE_CAPACITY + extra) {
        tapped.0.emit(ObservedActivity::Anomaly {
            observer: "observer".into(),
            surface: surface(PAUSE),
        });
    }
    tapped.0.emit(ObservedActivity::Anomaly {
        observer: "observer".into(),
        surface: surface("no-such-spirit"),
    });
    let stats = c.intake.stats();
    assert_eq!(stats.accepted, INTAKE_CAPACITY as u64);
    assert_eq!(stats.overflowed, extra as u64);
    assert_eq!(stats.unattributed, 1);
    assert_eq!(
        tapped.1.anomalies(),
        INTAKE_CAPACITY + extra + 1,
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
    c.intake
        .tap(Arc::new(Recorded::default()) as Arc<dyn ActivitySink>)
        .emit(ObservedActivity::Anomaly {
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
    ] {
        assert!(main.contains(needle), "main.rs must contain `{needle}`");
    }
    let pump = include_str!("../../src/hook_pump.rs");
    assert!(
        pump.contains("intake.tap(sink)"),
        "the pump's sink forks into the intake"
    );
}
