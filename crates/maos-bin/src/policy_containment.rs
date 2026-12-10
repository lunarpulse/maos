//! Story 24.4 — policy-driven containment: a real Observer signal becomes a journaled door
//! command **only** when an operator-installed rule authorizes that source, kind, subject,
//! confidence, action and target. The Observer reports; the Host enforces.
//!
//! * **Rules (D-24-4-02 A)** come from one operator-controlled TOML file named by
//!   [`CONFIG_ENV`], loaded at boot through the same protected-file reader the installer trust
//!   registry uses (trusted owner and ancestors, safe modes, no symlink substitution, a bounded
//!   read from the verified descriptor). Absent config disables containment (and installs no
//!   watches); a configured but unreadable, unprotected or invalid file is a boot refusal. Rule
//!   ids are unique, bounded and never a reserved principal name (the interactive shell's
//!   `shell`), matching is exact on `(source, kind, subject)` with a finite inclusive minimum
//!   confidence, and each rule carries exactly one typed action. Two rules with the same
//!   `(source, kind, subject)` are an ambiguous overlap and are refused; so are two watches on
//!   one tag (the Observer would use only the first).
//! * **Intake (D-24-4-03 A)**: the hook pump tells [`ContainmentIntake::note_emission`] of every
//!   scalar write when it RECEIVES it, before any hook runs: the subject's incarnation (PID, boot
//!   nonce, runtime publication) and the monotonic receipt time are fixed there. [`ContainmentIntake::tap`]
//!   wraps the root's Observer activity sink; a typed `Anomaly` is forked into a bounded queue
//!   BEFORE the lossy rendering, joined by the scalar's emission sequence to that receipt. An
//!   anomaly whose original attribution cannot be proven (no receipt, or the subject is no longer
//!   that incarnation) is counted as unattributed and never acted on. Nothing is parsed from prose.
//! * **Authority (D-24-4-01 A)**: a matched rule is submitted through the door's ordinary
//!   admission as the Host-minted `policy:<rule>` principal. The incarnation the signal was
//!   attributed to is bound to the operation and re-checked by the door under the Spirit's lock
//!   at execution; a posture rule additionally may never raise the posture the Spirit has then.
//! * **Interval (D-24-4-04 A)**: an observation older than the interval (or from the future) is
//!   stale and acts on nothing; an admitted command must land by `received_at + interval` (one
//!   absolute deadline on the Host's monotonic clock). A command still queued at that moment is
//!   withdrawn; a started or late one is the visible `DeadlineMissed`, never a green stop.
//! * **Duplicates (D-24-4-05 A)**: one claim per `(rule generation, source, sequence, target
//!   boot, target pid)`, taken before submission; a duplicate never submits. The durable
//!   pre-effect evidence is the door's own admission decision row; the terminal result is the
//!   completion receipt. No automatic replay.
//! * **Visibility (D-24-4-06)**: every reconciliation outcome except "no rule matched" and every
//!   change of the intake's loss counters is journaled as a typed `containment.*` row in the
//!   Transparency Log (ids, codes and counters only; no prose from a Spirit).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use maos_control::{
    CommandAdmission, OperatorCommand, OperatorCommandPort, OperatorOutcome, COMMAND_QUEUED,
    COMMAND_WITHDRAWN,
};
use maos_domain::invariants::i7::ScalarTapEvent;
use maos_domain::ports::{OperatorPrincipal, TrustedRuleLoader, SINGLE_BEARER_IDENTITY};
use observer::{ActivitySink, AnomalyKind, DriftDirection, ObservedActivity, WatchThreshold};
use serde::Deserialize;

use crate::operator_door::OperatorDoor;
use crate::operator_wiring::SHELL_RULE;

/// The operator-controlled containment configuration file (read once at boot).
pub const CONFIG_ENV: &str = "MAOS_CONTAINMENT_POLICY_FILE";
/// Default deadline interval.
pub const DEFAULT_INTERVAL_MS: u64 = 1_000;
const MAX_INTERVAL_MS: u64 = 60_000;
const MAX_RULES: usize = 64;
const MAX_WATCHES: usize = 16;
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// Bound of the observation intake queue.
pub const INTAKE_CAPACITY: usize = 64;
const LEDGER_CAPACITY: usize = 256;
/// Receipts kept between a scalar's receipt by the pump and its anomaly (a hook runs within one
/// delivery); older ones are forgotten and their anomaly is then unattributed.
const EMISSION_CAPACITY: usize = 256;
const SCALAR_MEMORY: usize = 1_024;
/// Principal names the Host mints itself; a rule may not take one (`policy:shell` is the
/// interactive shell's identity, `single-bearer` the shared bearer's).
const RESERVED_RULE_IDS: &[&str] = &[SHELL_RULE, SINGLE_BEARER_IDENTITY];

// ── configuration ──────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    interval_ms: Option<u64>,
    #[serde(default)]
    namespace: Vec<String>,
    #[serde(default)]
    watch: Vec<RawWatch>,
    #[serde(default)]
    rule: Vec<RawRule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWatch {
    tag: String,
    threshold: f64,
    direction: String,
    warn_margin: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    id: String,
    source: String,
    kind: String,
    subject: String,
    min_confidence: f64,
    action: String,
    posture: Option<String>,
    token_id: Option<String>,
}

/// A destination posture a rule may bind. Never above the Spirit's current one at execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PostureName {
    Cautious,
    Assistive,
    AutonomousWithHalt,
}

impl PostureName {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "cautious" => Some(Self::Cautious),
            "assistive" => Some(Self::Assistive),
            "autonomous-with-halt" => Some(Self::AutonomousWithHalt),
            _ => None,
        }
    }

    fn wire(self) -> &'static str {
        match self {
            Self::Cautious => "cautious",
            Self::Assistive => "assistive",
            Self::AutonomousWithHalt => "autonomous-with-halt",
        }
    }

    /// The door's status spelling (`{:?}` of the kernel posture).
    fn from_status(text: &str) -> Option<Self> {
        match text {
            "Cautious" => Some(Self::Cautious),
            "Assistive" => Some(Self::Assistive),
            "AutonomousWithHalt" => Some(Self::AutonomousWithHalt),
            _ => None,
        }
    }
}

/// The one typed action of a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Pause,
    Unload,
    /// Shift to this named, non-escalating posture.
    Posture(PostureName),
    /// Revoke exactly this token (32 lowercase hex), only when its ownership by the observed
    /// incarnation is proven.
    Revoke {
        token_id: String,
    },
}

/// One installed rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub id: String,
    pub source: String,
    pub kind: AnomalyKind,
    pub subject: String,
    pub min_confidence: f64,
    pub action: Action,
}

/// A configured drift watch (distinct from a rule's confidence threshold).
#[derive(Debug, Clone, PartialEq)]
pub struct WatchSpec {
    pub tag: String,
    pub threshold: f64,
    pub direction: DriftDirection,
    pub warn_margin: f64,
}

/// Why a configuration was refused. Carries no file content beyond ids and field names.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("containment config is unreadable or too large")]
    Unreadable,
    #[error("containment config is not protected from the bearer holder (owner, mode, ancestors, link or replacement)")]
    Unprotected,
    #[error("containment config is not valid TOML for the containment schema")]
    Malformed,
    #[error("containment interval must be 1..={MAX_INTERVAL_MS} ms")]
    BadInterval,
    #[error("too many rules or watches")]
    TooMany,
    #[error("rule id is empty, oversized or outside [A-Za-z0-9._-]")]
    BadRuleId,
    #[error("rule id {0} is a reserved principal name")]
    ReservedRuleId(String),
    #[error("duplicate rule id")]
    DuplicateRuleId,
    #[error("rule {0}: source or subject is empty or oversized")]
    BadSelector(String),
    #[error("rule {0}: unknown kind")]
    UnknownKind(String),
    #[error("rule {0}: min_confidence must be finite and within [0,1]")]
    BadConfidence(String),
    #[error("rule {0}: action is unknown or its parameters do not fit it")]
    BadAction(String),
    #[error("rules {0} and {1} select the same source, kind and subject")]
    Overlap(String, String),
    #[error("watch is malformed")]
    BadWatch,
    #[error("two watches name the same tag; the Observer would use only the first")]
    DuplicateWatch,
}

/// The loaded, validated containment configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct ContainmentConfig {
    /// FNV-1a of the file bytes: names this rule generation in every claim.
    pub generation: u64,
    pub interval: Duration,
    pub namespace: Vec<String>,
    pub watches: Vec<WatchSpec>,
    pub rules: Vec<Rule>,
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn selector_ok(text: &str) -> bool {
    !text.is_empty() && text.len() <= 128 && !text.chars().any(char::is_control)
}

impl ContainmentConfig {
    /// Parse and validate `text`.
    ///
    /// # Errors
    /// A typed [`ConfigError`]; nothing is partially enabled.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let raw: RawConfig = toml::from_str(text).map_err(|_| ConfigError::Malformed)?;
        let interval_ms = raw.interval_ms.unwrap_or(DEFAULT_INTERVAL_MS);
        if interval_ms == 0 || interval_ms > MAX_INTERVAL_MS {
            return Err(ConfigError::BadInterval);
        }
        if raw.rule.len() > MAX_RULES || raw.watch.len() > MAX_WATCHES {
            return Err(ConfigError::TooMany);
        }
        let mut watches = Vec::new();
        let mut tags = HashSet::new();
        for watch in raw.watch {
            let direction = match watch.direction.as_str() {
                "above" => DriftDirection::Above,
                "below" => DriftDirection::Below,
                _ => return Err(ConfigError::BadWatch),
            };
            if !selector_ok(&watch.tag) {
                return Err(ConfigError::BadWatch);
            }
            // The Observer finds a watch by tag and uses the first: a second one is dead config.
            if !tags.insert(watch.tag.clone()) {
                return Err(ConfigError::DuplicateWatch);
            }
            // The Observer constructor is the arbiter of finiteness.
            WatchThreshold::new(
                watch.tag.clone(),
                watch.threshold,
                direction,
                watch.warn_margin,
            )
            .map_err(|_| ConfigError::BadWatch)?;
            watches.push(WatchSpec {
                tag: watch.tag,
                threshold: watch.threshold,
                direction,
                warn_margin: watch.warn_margin,
            });
        }
        let mut rules: Vec<Rule> = Vec::new();
        let mut ids = HashSet::new();
        let mut selectors: BTreeMap<(String, u8, String), String> = BTreeMap::new();
        for rule in raw.rule {
            if !is_id(&rule.id) {
                return Err(ConfigError::BadRuleId);
            }
            if RESERVED_RULE_IDS.contains(&rule.id.as_str()) {
                return Err(ConfigError::ReservedRuleId(rule.id));
            }
            if !ids.insert(rule.id.clone()) {
                return Err(ConfigError::DuplicateRuleId);
            }
            if !selector_ok(&rule.source) || !selector_ok(&rule.subject) {
                return Err(ConfigError::BadSelector(rule.id));
            }
            let kind = match rule.kind.as_str() {
                "drift-early-warning" => AnomalyKind::DriftEarlyWarning,
                "structural-anomaly-suspect" => AnomalyKind::StructuralAnomalySuspect,
                _ => return Err(ConfigError::UnknownKind(rule.id)),
            };
            if !rule.min_confidence.is_finite() || !(0.0..=1.0).contains(&rule.min_confidence) {
                return Err(ConfigError::BadConfidence(rule.id));
            }
            let action = match (
                rule.action.as_str(),
                rule.posture.as_deref(),
                rule.token_id.as_deref(),
            ) {
                ("pause", None, None) => Action::Pause,
                ("unload", None, None) => Action::Unload,
                ("posture", Some(posture), None) => match PostureName::parse(posture) {
                    Some(posture) => Action::Posture(posture),
                    None => return Err(ConfigError::BadAction(rule.id)),
                },
                ("revoke", None, Some(token))
                    if token.len() == 32
                        && token
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
                {
                    Action::Revoke {
                        token_id: token.to_owned(),
                    }
                }
                _ => return Err(ConfigError::BadAction(rule.id)),
            };
            let key = (
                rule.source.clone(),
                match kind {
                    AnomalyKind::DriftEarlyWarning => 0,
                    AnomalyKind::StructuralAnomalySuspect => 1,
                },
                rule.subject.clone(),
            );
            if let Some(first) = selectors.insert(key, rule.id.clone()) {
                return Err(ConfigError::Overlap(first, rule.id));
            }
            rules.push(Rule {
                id: rule.id,
                source: rule.source,
                kind,
                subject: rule.subject,
                min_confidence: rule.min_confidence,
                action,
            });
        }
        Ok(Self {
            generation: fnv1a(text.as_bytes()),
            interval: Duration::from_millis(interval_ms),
            namespace: raw.namespace,
            watches,
            rules,
        })
    }

    /// Load the file at `path` (bounded, regular, UTF-8) through the installer-trust protected
    /// reader: trusted owner and ancestors, safe modes, no symlink substitution, and the bytes
    /// read from the one verified descriptor. In a debug build the invoking uid is a trusted
    /// owner too (the affordance the installer trust tests use); a release build trusts root only.
    ///
    /// # Errors
    /// [`ConfigError::Unreadable`], [`ConfigError::Unprotected`] or the parse error.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let read = crate::operator_trust::read_installer_file(path, MAX_FILE_BYTES);
        let bytes = read.map_err(|why| match why {
            Some(_) => ConfigError::Unprotected,
            None => ConfigError::Unreadable,
        })?;
        let text = String::from_utf8(bytes).map_err(|_| ConfigError::Unreadable)?;
        Self::parse(&text)
    }

    /// `Ok(None)` when [`CONFIG_ENV`] is unset or blank (containment disabled).
    ///
    /// # Errors
    /// The configured file is unreadable or invalid: a boot refusal, never the absent case.
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        match std::env::var_os(CONFIG_ENV).filter(|value| !value.is_empty()) {
            None => Ok(None),
            Some(path) => Self::load(Path::new(&path)).map(Some),
        }
    }

    /// The rule that matches `observation`, if any: exact source, kind and subject, and a
    /// confidence at or above the rule's minimum (equality matches).
    #[must_use]
    pub fn matching(&self, observation: &Observation) -> Option<&Rule> {
        self.rules.iter().find(|rule| {
            rule.source == observation.source
                && rule.kind == observation.kind
                && rule.subject == observation.subject
                && f64::from(observation.confidence) >= rule.min_confidence
        })
    }
}

/// The process-wide configuration the shared Observer constructor reads (set once at boot).
static ACTIVE: OnceLock<Option<Arc<ContainmentConfig>>> = OnceLock::new();

/// Install the boot configuration (`None` = disabled). Set once; later calls are ignored.
pub fn install_config(config: Option<Arc<ContainmentConfig>>) {
    let _ = ACTIVE.set(config);
}

fn active_config() -> Option<Arc<ContainmentConfig>> {
    ACTIVE.get().cloned().flatten()
}

/// THE shared Observer construction (Story 17-4 CR-2 plus Story 24.4): its own id, the drift
/// watches and namespace of the active containment configuration (none by default), and the
/// root's activity sink.
#[must_use]
pub fn build_observer(spirit_id: &str, sink: Arc<dyn ActivitySink>) -> observer::Observer {
    observer_with(spirit_id, sink, active_config().as_deref())
}

/// [`build_observer`] over an explicit configuration.
#[must_use]
pub fn observer_with(
    spirit_id: &str,
    sink: Arc<dyn ActivitySink>,
    config: Option<&ContainmentConfig>,
) -> observer::Observer {
    let base = match config {
        Some(config) => {
            let scope = if config.namespace.is_empty() {
                observer::PrincipalScope::all()
            } else {
                observer::PrincipalScope::from_patterns(config.namespace.iter())
            };
            let watches = config
                .watches
                .iter()
                .filter_map(|watch| {
                    WatchThreshold::new(
                        watch.tag.clone(),
                        watch.threshold,
                        watch.direction,
                        watch.warn_margin,
                    )
                    .ok()
                })
                .collect();
            observer::Observer::watching(scope, watches)
        }
        None => observer::Observer::default(),
    };
    base.with_id(spirit_id).with_activity_sink(sink)
}

// ── observations ───────────────────────────────────────────────────────────────────────────────

/// The live incarnation of a Spirit: kernel PID, control-block boot nonce and the publication of
/// its runtime object (a hot swap keeps the first two and changes the third).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Incarnation {
    pub pid: u32,
    pub boot_nonce: u64,
    pub generation: u64,
}

/// Where the Host reads a Spirit's CURRENT incarnation.
pub trait IncarnationSource: Send + Sync + 'static {
    fn current(&self, spirit_id: &str) -> Option<Incarnation>;
}

impl IncarnationSource for OperatorDoor {
    fn current(&self, spirit_id: &str) -> Option<Incarnation> {
        let (pid, boot_nonce, generation) = self.live_incarnation(spirit_id)?;
        Some(Incarnation {
            pid,
            boot_nonce,
            generation,
        })
    }
}

/// A monotonic clock (never wall time).
pub trait MonoClock: Send + Sync + 'static {
    fn now(&self) -> Duration;
}

/// The production clock: time since this clock was made.
pub struct SystemMono(Instant);

impl SystemMono {
    #[must_use]
    pub fn new() -> Self {
        Self(Instant::now())
    }
}

impl Default for SystemMono {
    fn default() -> Self {
        Self::new()
    }
}

impl MonoClock for SystemMono {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// One typed Observer signal with the trusted metadata the Host attached at receipt.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    /// The compiled-in Observer's own id (Host-constructed, not payload text).
    pub source: String,
    pub kind: AnomalyKind,
    pub subject: String,
    pub confidence: f32,
    /// The subject's incarnation when the pump received the scalar behind this signal.
    pub incarnation: Incarnation,
    /// The scalar's emission sequence (unique within a root, strictly increasing).
    pub sequence: u64,
    /// Monotonic time at which the pump received the scalar.
    pub received_at: Duration,
}

/// Intake counters: every loss is visible.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct IntakeStats {
    pub accepted: u64,
    /// The bounded queue was full or closed.
    pub overflowed: u64,
    /// The signal's original attribution could not be proven: no receipt of its scalar, a
    /// subject with no live incarnation, or a subject that is no longer the incarnation the
    /// scalar was received for (or no source was installed).
    pub unattributed: u64,
}

#[derive(Debug, Clone, Copy)]
struct Emission {
    incarnation: Incarnation,
    received_at: Duration,
}

#[derive(Default)]
struct Emissions {
    order: VecDeque<(String, u64)>,
    noted: HashMap<(String, u64), Emission>,
}

/// The bounded Host intake of typed observations.
pub struct ContainmentIntake {
    tx: SyncSender<Observation>,
    rx: Mutex<Receiver<Observation>>,
    clock: Arc<dyn MonoClock>,
    incarnations: OnceLock<Weak<dyn IncarnationSource>>,
    emissions: Mutex<Emissions>,
    /// `(observer, subject)` -> the emission sequence of the scalar that observer last reported
    /// for that subject (the Observer emits a scalar, then its anomaly, in one hook).
    last_scalar: Mutex<HashMap<(String, String), u64>>,
    accepted: AtomicU64,
    overflowed: AtomicU64,
    unattributed: AtomicU64,
    wake: Arc<tokio::sync::Notify>,
}

impl ContainmentIntake {
    #[must_use]
    pub fn new(clock: Arc<dyn MonoClock>) -> Arc<Self> {
        let (tx, rx) = sync_channel(INTAKE_CAPACITY);
        Arc::new(Self {
            tx,
            rx: Mutex::new(rx),
            clock,
            incarnations: OnceLock::new(),
            emissions: Mutex::default(),
            last_scalar: Mutex::default(),
            accepted: AtomicU64::new(0),
            overflowed: AtomicU64::new(0),
            unattributed: AtomicU64::new(0),
            wake: Arc::new(tokio::sync::Notify::new()),
        })
    }

    /// The production intake over the system monotonic clock. [`Containment`] reads its time from
    /// the intake it serves, so the clock that stamps a signal and the clock that judges its age
    /// are one clock by construction.
    #[must_use]
    pub fn system() -> Arc<Self> {
        Self::new(Arc::new(SystemMono::new()))
    }

    /// The clock this intake stamps receipts with.
    #[must_use]
    pub fn clock(&self) -> Arc<dyn MonoClock> {
        Arc::clone(&self.clock)
    }

    /// Bind where incarnations are read (the door), held WEAKLY so the intake never keeps the
    /// door alive. Set once.
    pub fn set_incarnations<S: IncarnationSource>(&self, source: &Arc<S>) {
        let concrete: Weak<S> = Arc::downgrade(source);
        let weak: Weak<dyn IncarnationSource> = concrete;
        let _ = self.incarnations.set(weak);
    }

    fn current(&self, spirit_id: &str) -> Option<Incarnation> {
        self.incarnations
            .get()
            .and_then(Weak::upgrade)
            .and_then(|source| source.current(spirit_id))
    }

    /// The pump has just RECEIVED this scalar write, before any hook ran: fix its subject's
    /// incarnation and the monotonic receipt time now. A later anomaly derived from this scalar
    /// carries these, never whatever the subject is by the time a hook emits it.
    pub fn note_emission(&self, event: &ScalarTapEvent) {
        let Some(incarnation) = self.current(&event.spirit_id) else {
            return;
        };
        let emission = Emission {
            incarnation,
            received_at: self.clock.now(),
        };
        let mut emissions = self
            .emissions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let key = (event.spirit_id.clone(), event.seq);
        if emissions.noted.insert(key.clone(), emission).is_none() {
            emissions.order.push_back(key);
        }
        while emissions.order.len() > EMISSION_CAPACITY {
            if let Some(oldest) = emissions.order.pop_front() {
                emissions.noted.remove(&oldest);
            }
        }
    }

    /// Wrap `inner`: every `Anomaly` is forked here first, then rendered by `inner` unchanged.
    #[must_use]
    pub fn tap(self: &Arc<Self>, inner: Arc<dyn ActivitySink>) -> Arc<dyn ActivitySink> {
        Arc::new(TapSink {
            intake: Arc::clone(self),
            inner,
        })
    }

    fn note_scalar(&self, observer: &str, subject: &str, sequence: u64) {
        let mut last = self
            .last_scalar
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if last.len() >= SCALAR_MEMORY {
            last.clear();
        }
        last.insert((observer.to_owned(), subject.to_owned()), sequence);
    }

    fn lose_unattributed(&self) {
        self.unattributed.fetch_add(1, Ordering::Relaxed);
        self.wake.notify_one();
    }

    fn accept(&self, source: &str, surface: &observer::ObserverSurface) {
        let sequence = self
            .last_scalar
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&(source.to_owned(), surface.subject.clone()));
        let emission = sequence.and_then(|sequence| {
            self.emissions
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .noted
                .get(&(surface.subject.clone(), sequence))
                .copied()
                .map(|emission| (sequence, emission))
        });
        let Some((sequence, emission)) = emission else {
            self.lose_unattributed();
            return;
        };
        // The subject must still be the incarnation the scalar was received for.
        if self.current(&surface.subject) != Some(emission.incarnation) {
            self.lose_unattributed();
            return;
        }
        let observation = Observation {
            source: source.to_owned(),
            kind: surface.anomaly_kind,
            subject: surface.subject.clone(),
            confidence: surface.confidence,
            incarnation: emission.incarnation,
            sequence,
            received_at: emission.received_at,
        };
        match self.tx.try_send(observation) {
            Ok(()) => {
                self.accepted.fetch_add(1, Ordering::Relaxed);
                self.wake.notify_one();
            }
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.overflowed.fetch_add(1, Ordering::Relaxed);
                self.wake.notify_one();
            }
        }
    }

    #[must_use]
    pub fn stats(&self) -> IntakeStats {
        IntakeStats {
            accepted: self.accepted.load(Ordering::Relaxed),
            overflowed: self.overflowed.load(Ordering::Relaxed),
            unattributed: self.unattributed.load(Ordering::Relaxed),
        }
    }

    fn drain(&self) -> Vec<Observation> {
        let rx = self.rx.lock().unwrap_or_else(|error| error.into_inner());
        rx.try_iter().collect()
    }
}

struct TapSink {
    intake: Arc<ContainmentIntake>,
    inner: Arc<dyn ActivitySink>,
}

impl std::fmt::Debug for TapSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TapSink").finish_non_exhaustive()
    }
}

impl ActivitySink for TapSink {
    fn emit(&self, activity: ObservedActivity) {
        match &activity {
            ObservedActivity::Scalar {
                observer,
                spirit_id,
                seq,
                ..
            } => self.intake.note_scalar(observer, spirit_id, *seq),
            ObservedActivity::Anomaly { observer, surface } => {
                self.intake.accept(observer, surface);
            }
            ObservedActivity::Consolidated { .. } => {}
        }
        self.inner.emit(activity);
    }
}

// ── the reconciler ─────────────────────────────────────────────────────────────────────────────

/// Proof that a token belongs to one incarnation. The kernel registry exposes no token-to-owner
/// lookup, so the production default proves nothing and every revoke rule refuses.
pub trait TokenOwnership: Send + Sync + 'static {
    fn proves(&self, token_id: &str, owner: &Incarnation) -> bool;
}

/// The production default: no ownership can be proven, so a revoke rule never acts.
pub struct NoOwnershipProof;

impl TokenOwnership for NoOwnershipProof {
    fn proves(&self, _token_id: &str, _owner: &Incarnation) -> bool {
        false
    }
}

/// What one observation led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutcomeKind {
    /// No rule selected this signal: nothing was submitted.
    NoMatch,
    /// Older than the interval or from the future: nothing was submitted.
    Stale,
    /// Already claimed: nothing was submitted.
    Duplicate,
    /// Refused before submission (`incarnation_changed`, `posture_upward`,
    /// `ownership_unproven`, `posture_unreadable`, `policy_identity_refused`).
    Refused(&'static str),
    /// The door's admission refused it (typed code); nothing ran.
    Denied(String),
    /// Not finished by the deadline: a still-queued command was withdrawn (it never runs and
    /// carries no operation id); a started or late one keeps its operation id. Degraded, never
    /// a stop.
    DeadlineMissed,
    /// Admitted, ran and completed by the deadline.
    Completed,
    /// Admitted and ran; the door answered a typed failure.
    Failed(String),
}

impl OutcomeKind {
    /// The fixed code of this outcome and, where the door or the command gave one, its typed
    /// detail code. Never free text.
    fn code(&self) -> (&str, Option<&str>) {
        match self {
            Self::NoMatch => ("no_match", None),
            Self::Stale => ("stale", None),
            Self::Duplicate => ("duplicate", None),
            Self::Refused(reason) => (*reason, None),
            Self::Denied(code) => ("denied", Some(code.as_str())),
            Self::DeadlineMissed => ("deadline_missed", None),
            Self::Completed => ("completed", None),
            Self::Failed(code) => ("failed", Some(code.as_str())),
        }
    }
}

/// One ledger row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub rule_id: Option<String>,
    pub subject: String,
    pub sequence: u64,
    pub kind: OutcomeKind,
    /// The door's operation id when a command was admitted and still exists (a withdrawn
    /// command has none).
    pub operation_id: Option<String>,
}

/// Counters for submissions, so "zero submissions" is a number.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReconcileStats {
    pub submitted: u64,
    pub completed: u64,
    /// Submitted commands withdrawn while still queued at the deadline.
    pub withdrawn: u64,
}

type ClaimKey = (u64, String, u64, u64, u32);

/// Matches observations to rules and submits them through the door.
pub struct Containment {
    config: Arc<ContainmentConfig>,
    door: Arc<OperatorDoor>,
    intake: Arc<ContainmentIntake>,
    clock: Arc<dyn MonoClock>,
    ownership: Arc<dyn TokenOwnership>,
    claims: Mutex<HashSet<ClaimKey>>,
    ledger: Mutex<VecDeque<Outcome>>,
    /// The loss counters last journaled.
    reported: Mutex<IntakeStats>,
    submitted: AtomicU64,
    completed: AtomicU64,
    withdrawn: AtomicU64,
}

impl Containment {
    /// The reconciler of `intake`, on the intake's own clock (one clock stamps a signal and
    /// judges its age).
    #[must_use]
    pub fn new(
        config: Arc<ContainmentConfig>,
        door: Arc<OperatorDoor>,
        intake: Arc<ContainmentIntake>,
        ownership: Arc<dyn TokenOwnership>,
    ) -> Arc<Self> {
        Arc::new(Self {
            config,
            door,
            clock: intake.clock(),
            intake,
            ownership,
            claims: Mutex::new(HashSet::new()),
            ledger: Mutex::new(VecDeque::new()),
            reported: Mutex::new(IntakeStats::default()),
            submitted: AtomicU64::new(0),
            completed: AtomicU64::new(0),
            withdrawn: AtomicU64::new(0),
        })
    }

    #[must_use]
    pub fn stats(&self) -> ReconcileStats {
        ReconcileStats {
            submitted: self.submitted.load(Ordering::Relaxed),
            completed: self.completed.load(Ordering::Relaxed),
            withdrawn: self.withdrawn.load(Ordering::Relaxed),
        }
    }

    /// Every outcome so far, oldest first (bounded).
    #[must_use]
    pub fn ledger(&self) -> Vec<Outcome> {
        self.ledger
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    fn record(&self, outcome: Outcome) -> Outcome {
        let mut ledger = self
            .ledger
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if ledger.len() >= LEDGER_CAPACITY {
            ledger.pop_front();
        }
        ledger.push_back(outcome.clone());
        outcome
    }

    /// Journal one outcome as a typed row at the subject's PID. "No rule matched" is not an
    /// event; a failed write leaves the in-memory ledger as the only record (and says so).
    fn journal(&self, outcome: &Outcome, pid: u32) {
        let (code, detail) = outcome.kind.code();
        if outcome.kind == OutcomeKind::NoMatch {
            return;
        }
        let receipt = serde_json::json!({
            "rule_id": outcome.rule_id,
            "subject": outcome.subject,
            "sequence": outcome.sequence,
            "outcome": code,
            "detail": detail,
            "operation_id": outcome.operation_id,
        });
        if let Err(error) = self.door.journal_containment(
            pid,
            &format!("containment.outcome:{code}"),
            receipt.to_string().as_bytes(),
        ) {
            eprintln!("maos: containment outcome row not journaled: {error}");
        }
    }

    /// Journal the intake's loss counters when they moved since the last row.
    fn journal_losses(&self) {
        let now = self.intake.stats();
        let mut reported = self
            .reported
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if now.overflowed == reported.overflowed && now.unattributed == reported.unattributed {
            return;
        }
        let receipt = serde_json::json!({
            "accepted": now.accepted,
            "overflowed": now.overflowed,
            "unattributed": now.unattributed,
        });
        match self.door.journal_containment(
            0,
            "containment.intake_loss",
            receipt.to_string().as_bytes(),
        ) {
            Ok(()) => *reported = now,
            Err(error) => eprintln!("maos: containment intake-loss row not journaled: {error}"),
        }
    }

    /// Drain the intake and handle every observation, in arrival order; then journal any change
    /// in the intake's loss counters.
    pub async fn service_once(&self) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        for observation in self.intake.drain() {
            outcomes.push(self.handle(observation).await);
        }
        self.journal_losses();
        outcomes
    }

    /// The production loop: wake on intake, finish by observation time + interval.
    pub fn spawn(
        self: Arc<Self>,
        cancel: tokio_util::sync::CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        let wake = Arc::clone(&self.intake.wake);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = cancel.cancelled() => return,
                    () = wake.notified() => { self.service_once().await; }
                }
            }
        })
    }

    /// Handle ONE observation (what [`Self::service_once`] does per queued observation).
    pub async fn handle(&self, observation: Observation) -> Outcome {
        let done = |rule: Option<&Rule>, kind: OutcomeKind, operation_id: Option<String>| {
            let outcome = self.record(Outcome {
                rule_id: rule.map(|rule| rule.id.clone()),
                subject: observation.subject.clone(),
                sequence: observation.sequence,
                kind,
                operation_id,
            });
            self.journal(&outcome, observation.incarnation.pid);
            outcome
        };
        let now = self.clock.now();
        // A signal from the future carries an invalid time; one older than the interval cannot
        // be contained within it. Neither acts on anything.
        if observation.received_at > now || now - observation.received_at > self.config.interval {
            return done(None, OutcomeKind::Stale, None);
        }
        let Some(rule) = self.config.matching(&observation) else {
            return done(None, OutcomeKind::NoMatch, None);
        };
        let claim = (
            self.config.generation,
            observation.source.clone(),
            observation.sequence,
            observation.incarnation.boot_nonce,
            observation.incarnation.pid,
        );
        if !self
            .claims
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(claim)
        {
            return done(Some(rule), OutcomeKind::Duplicate, None);
        }
        // The target must still be the incarnation the signal was attributed to.
        if self.door.current(&observation.subject) != Some(observation.incarnation) {
            return done(
                Some(rule),
                OutcomeKind::Refused("incarnation_changed"),
                None,
            );
        }
        let command = match &rule.action {
            Action::Pause => OperatorCommand::Pause {
                spirit_id: observation.subject.clone(),
            },
            Action::Unload => OperatorCommand::Unload {
                spirit_id: observation.subject.clone(),
            },
            Action::Posture(to) => {
                // An early refusal only: the door enforces non-escalation against the posture the
                // Spirit has when the command actually runs.
                let current = self
                    .door
                    .spirit_status(&observation.subject)
                    .and_then(|row| PostureName::from_status(&row.posture));
                match current {
                    None => {
                        return done(Some(rule), OutcomeKind::Refused("posture_unreadable"), None)
                    }
                    Some(current) if *to > current => {
                        return done(Some(rule), OutcomeKind::Refused("posture_upward"), None)
                    }
                    Some(_) => OperatorCommand::Posture {
                        spirit_id: observation.subject.clone(),
                        posture: to.wire().to_owned(),
                    },
                }
            }
            Action::Revoke { token_id } => {
                if !self.ownership.proves(token_id, &observation.incarnation) {
                    return done(Some(rule), OutcomeKind::Refused("ownership_unproven"), None);
                }
                OperatorCommand::RevokeToken {
                    token_id: token_id.clone(),
                }
            }
        };
        // The Host mints the policy identity from the rule it matched; no request field can
        // select one.
        let principal = match TrustedRuleLoader::installed().admit_rule(&rule.id) {
            Ok(admitted) => OperatorPrincipal::policy_rule(admitted),
            Err(_) => {
                return done(
                    Some(rule),
                    OutcomeKind::Refused("policy_identity_refused"),
                    None,
                )
            }
        };
        let admitted = match self.door.admit(&principal, &command) {
            CommandAdmission::Admitted(admitted) => admitted,
            CommandAdmission::Replayed(_) => {
                return done(Some(rule), OutcomeKind::Denied("replayed".into()), None)
            }
            CommandAdmission::Refused(refusal) => {
                return done(
                    Some(rule),
                    OutcomeKind::Denied(format!("{refusal:?}")),
                    None,
                )
            }
        };
        let operation_id = admitted.correlation().to_owned();
        self.door.bind_policy_incarnation(
            &operation_id,
            &observation.subject,
            (
                observation.incarnation.pid,
                observation.incarnation.boot_nonce,
                observation.incarnation.generation,
            ),
            matches!(rule.action, Action::Posture(_)),
        );
        // ONE absolute deadline on the Host's monotonic clock, fixed by the observation.
        let deadline = observation.received_at + self.config.interval;
        let budget = deadline.saturating_sub(self.clock.now());
        // Admission consumed the whole budget: nothing is submitted, so nothing can start
        // after the deadline (a later DeadlineMissed row would not undo a pause or unload).
        if budget.is_zero() {
            self.door.release_policy_binding(&operation_id);
            return done(Some(rule), OutcomeKind::DeadlineMissed, None);
        }
        self.submitted.fetch_add(1, Ordering::Relaxed);
        let submission = self.door.submit(admitted, command, budget);
        let (state, completion) = (submission.state, submission.completion);
        let wait_clock = Arc::clone(&self.clock);
        let waited = tokio::task::spawn_blocking(move || {
            // The wait is measured from the deadline, not from whenever this worker starts.
            completion.recv_timeout(deadline.saturating_sub(wait_clock.now()))
        })
        .await;
        let timely = self.clock.now() <= deadline;
        let mut withdrawn = false;
        let kind = match waited {
            Ok(Ok(OperatorOutcome::Completed(_))) if timely => {
                self.completed.fetch_add(1, Ordering::Relaxed);
                OutcomeKind::Completed
            }
            // It completed, but not by the deadline: the effect landed late, never a green stop.
            Ok(Ok(OperatorOutcome::Completed(_))) => OutcomeKind::DeadlineMissed,
            Ok(Ok(OperatorOutcome::NotFound { code, .. }))
            | Ok(Ok(OperatorOutcome::Conflict { code, .. }))
            | Ok(Ok(OperatorOutcome::Invalid { code, .. }))
            | Ok(Ok(OperatorOutcome::Failed { code, .. })) => OutcomeKind::Failed(code),
            Ok(Ok(OperatorOutcome::ReceiptMissing { .. })) => {
                OutcomeKind::Failed("operator_audit_failed".into())
            }
            // Timed out or the sender is gone. The shared word decides: winning the withdraw
            // means the command was still queued and now never runs; losing means it started
            // and its effect may still land (never a stop claim, never a retry).
            Ok(Err(_)) | Err(_) => {
                withdrawn = state
                    .compare_exchange(
                        COMMAND_QUEUED,
                        COMMAND_WITHDRAWN,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_ok();
                if withdrawn {
                    self.withdrawn.fetch_add(1, Ordering::Relaxed);
                    self.door.release_policy_binding(&operation_id);
                }
                OutcomeKind::DeadlineMissed
            }
        };
        done(Some(rule), kind, (!withdrawn).then_some(operation_id))
    }
}
