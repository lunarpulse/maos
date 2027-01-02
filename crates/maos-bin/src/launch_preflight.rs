#![cfg(feature = "network")]

//! The launch gate list (story 35.7, AD-23, C-7): one ordered list of the gates installed boot
//! applies to a package before a pid exists, evaluated without a side effect, with one
//! disposition `{accepted | held | refused}`.
//!
//! Every gate calls the function boot calls (`verify_installed_launch`, `anchored_pin`,
//! `gate_manifest`, `check_gated_pins`, `check_declared_skills`, `check_consent_recipients`,
//! `refuse_without_migrator`, `check_model_provenance`, `BudgetGate::standing`); the list adds
//! only the order, the disposition and the precedence. The list writes nothing: what boot would
//! journal comes back as data in [`Disposition::effects`], and the readers it takes (holds, yank
//! rows, the CRL file, the log) are read-only handles, so a gate that wanted to write has no
//! handle to write with.
//!
//! `maos preflight` evaluates the list and discards the effects; installed boot evaluates it once
//! per member and applies them.
// maos-control: launch_preflight

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};

use crate::admission::{AdmissionRefusal, GatedManifest, ProviderCatalog};
use crate::foreign::gate::{self, ForeignDeps, ForeignForm, ForeignLaunchArtifact};

/// The code of a member whose component the runner cannot compile (or that imports an
/// unsupported `maos:spirit` major).
pub const CODE_COMPILE_FAILED: &str = "launch_compile_failed";
/// The code of a member a recorded auto-revoke yank or a revocation list rejects.
pub const CODE_REVOKED: &str = "launch_revoked";
/// The code of a gate that could not be evaluated: a refusal, never an admission (INV-5).
pub const CODE_GATE_UNAVAILABLE: &str = "launch_gate_unavailable";
/// The code of a member under an active quarantine hold (disposition `held`).
pub const CODE_HELD: &str = "launch_held";
/// The warning of a member whose yank outcome was recorded as `warn`.
pub const WARNING_YANKED: &str = "yanked";
/// The warning of a member with no budget entry under `budget_refusal = warn`.
pub const WARNING_UNBUDGETED: &str = "unbudgeted";

/// The gates, in the order the list runs them (`contract.yaml` `launch_preflight.gates_in_order`,
/// with the launch-artifact gate of D-35.7-02 after `gate_manifest`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    VerifyInstalledLaunch,
    PublisherPin,
    GateManifest,
    LaunchArtifact,
    ProviderPins,
    DeclaredSkills,
    ConsentRecipients,
    PromotionBus,
    ArchivedPredecessorMigrator,
    ModelProvenance,
    BudgetStanding,
    YankDisposition,
    RunnerCompile,
}

impl Gate {
    /// Every gate, in list order.
    pub const ALL: [Self; 13] = [
        Self::VerifyInstalledLaunch,
        Self::PublisherPin,
        Self::GateManifest,
        Self::LaunchArtifact,
        Self::ProviderPins,
        Self::DeclaredSkills,
        Self::ConsentRecipients,
        Self::PromotionBus,
        Self::ArchivedPredecessorMigrator,
        Self::ModelProvenance,
        Self::BudgetStanding,
        Self::YankDisposition,
        Self::RunnerCompile,
    ];

    /// The gate's name in the disposition document.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VerifyInstalledLaunch => "verify_installed_launch",
            Self::PublisherPin => "publisher_pin",
            Self::GateManifest => "gate_manifest",
            Self::LaunchArtifact => "launch_artifact",
            Self::ProviderPins => "provider_pins",
            Self::DeclaredSkills => "declared_skills",
            Self::ConsentRecipients => "consent_recipients",
            Self::PromotionBus => "promotion_bus",
            Self::ArchivedPredecessorMigrator => "archived_predecessor_migrator",
            Self::ModelProvenance => "model_provenance",
            Self::BudgetStanding => "budget_standing",
            Self::YankDisposition => "yank_disposition",
            Self::RunnerCompile => "runner_compile",
        }
    }
}

/// `refused` over `held` over `accepted` (the order of precedence).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Accepted,
    Held,
    Refused,
}

impl Outcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Held => "held",
            Self::Refused => "refused",
        }
    }
}

/// One failing gate: its stable code and a human detail (never a secret).
#[derive(Debug, Clone)]
pub struct GateFailure {
    pub gate: Gate,
    pub code: &'static str,
    pub detail: String,
    /// The refusal the gate's own function returned, when it is an [`AdmissionRefusal`]: boot
    /// journals the first refusal exactly as it did before the list existed. `None` for the codes
    /// the list adds (`launch_*`), which have no admission variant.
    pub refusal: Option<AdmissionRefusal>,
}

/// What boot would journal for an accepted or held member; the list returns it, boot applies it.
#[derive(Debug, Clone)]
pub enum Effect {
    /// The model-provenance governance row (`emit_model_provenance_event`).
    ModelProvenance(maos_registry::admission::ModelProvenanceRecord),
    /// The `budget.<subject>:unbudgeted` row and stderr line (`budget_gate::warn_unbudgeted`).
    Unbudgeted { subject: String },
}

/// The verdict on one member.
#[derive(Debug, Clone)]
pub struct Disposition {
    pub outcome: Outcome,
    /// The first refusal's code, else the hold's; `None` when accepted.
    pub code: Option<&'static str>,
    pub warnings: Vec<&'static str>,
    /// Every failing gate, in list order.
    pub failures: Vec<GateFailure>,
    /// Gates that could not run because a gate they need refused first.
    pub skipped: Vec<Gate>,
    pub effects: Vec<Effect>,
}

/// A refusal of the compile gate, or its inability to judge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileRefusal {
    /// [`CODE_COMPILE_FAILED`] or [`CODE_GATE_UNAVAILABLE`].
    pub code: &'static str,
    pub detail: String,
}

/// The component a launch holds, as the compile gate sees it.
#[cfg(feature = "wasm-host")]
pub type Artifact = crate::spirit_session::LaunchArtifact;
/// A build without the WASM host never reaches the compile gate (the launch-artifact gate refuses
/// `wasm_engine_off` first), so the artifact is a type no value of which exists.
#[cfg(not(feature = "wasm-host"))]
pub type Artifact = std::convert::Infallible;

/// Whether the runner would compile the component. Injected, so the list does not decide where
/// the compile runs (a sandboxed runner child in production, a stub in unit tests).
pub trait CompileCheck {
    /// # Errors
    /// [`CODE_COMPILE_FAILED`] when the runner's own compile refuses the bytes,
    /// [`CODE_GATE_UNAVAILABLE`] when the check could not run.
    fn check(&self, artifact: &Artifact) -> Result<(), CompileRefusal>;
}

/// The active quarantine holds, read-only.
pub trait HoldReader {
    /// # Errors
    /// The hold store could not be read.
    fn is_held(&self, spirit_id: &str, version: &str) -> Result<bool, String>;
}

/// A yank outcome the yank runtime recorded before its effect (D-35.7-05 A).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YankRecord {
    Warned,
    QuarantineRequested,
    AutoRevokeRequested,
}

/// The recorded yank outcome of an identity, read-only.
pub trait YankReader {
    /// The latest recorded outcome of `(spirit_id, version)`; `None` when none was recorded.
    ///
    /// # Errors
    /// The records could not be read.
    fn latest(&self, spirit_id: &str, version: &str) -> Result<Option<YankRecord>, String>;
}

/// The signed revocation list the Host would apply, read-only.
pub trait RevocationReader {
    /// Whether a verified list names `class`@`version`.
    ///
    /// # Errors
    /// A list is present and cannot be verified or matched.
    fn revoked(&self, class: &str, version: &str) -> Result<bool, String>;
}

/// One installed member to evaluate: its name and the manifest path of its installed package.
#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    pub manifest: PathBuf,
}

/// Everything the list reads. Every handle is read-only.
pub struct Deps<'a> {
    pub crypto: &'a crate::crypto_provider::SelectedCrypto,
    pub pins: &'a dyn maos_domain::publisher_trust::PublisherTrustPort,
    pub providers: Option<&'a ProviderCatalog>,
    /// The Host's log, opened for reading (the skills gate queries approvals).
    pub log: &'a TransparencyLogAdapter,
    /// Boot's `host_knows` at this point in boot order.
    pub known_recipient: &'a dyn Fn(&str) -> bool,
    /// Whether the intent-promotion bus is wired (a manifest with a promotion set needs it).
    pub promotion_bus: bool,
    /// Whether the Host has a WASM engine (`wasm-host` and a host adapter).
    pub wasm_engine: bool,
    /// The FR11 archive root of the Host.
    pub archive_root: &'a Path,
    pub budget: &'a crate::budget_gate::BudgetGate,
    pub holds: &'a dyn HoldReader,
    pub yanks: &'a dyn YankReader,
    pub revocations: &'a dyn RevocationReader,
    pub compile: &'a dyn CompileCheck,
    /// What a foreign package needs; `None` while `foreign_agents` is off.
    pub foreign: Option<&'a ForeignDeps<'a>>,
    /// The operator's `[host.foreign_tools]`, which a WASM guest's declared tools are judged by.
    pub grants: &'a crate::foreign::config::ForeignGrants,
}

/// What a member leaves for boot to continue with: the gated manifest and the held component.
pub struct Launch {
    pub gated: GatedManifest,
    pub manifest_toml: String,
    /// `None` when the launch-artifact gate refused or the build has no WASM host.
    pub artifact: Option<Artifact>,
}

/// The disposition, and what a booting caller carries on with. `maos preflight` drops `launch`.
pub struct Evaluation {
    pub disposition: Disposition,
    pub launch: Option<Launch>,
    /// The one artifact of an admitted `container` or ACP package (`launch` is `None` for both forms).
    pub foreign: Option<Box<ForeignLaunchArtifact>>,
    /// The manifest text of a member whose manifest gate refused or which is foreign (`launch` is `None` then).
    rejected_manifest: Option<String>,
}

impl Evaluation {
    /// The manifest text the member verified with, when it got that far.
    #[must_use]
    pub fn manifest_toml(&self) -> Option<&str> {
        self.launch
            .as_ref()
            .map(|launch| launch.manifest_toml.as_str())
            .or(self.rejected_manifest.as_deref())
    }
}

struct Run {
    failures: Vec<GateFailure>,
    skipped: Vec<Gate>,
    warnings: Vec<&'static str>,
    effects: Vec<Effect>,
    held: bool,
}

impl Run {
    fn refuse(&mut self, gate: Gate, refusal: &AdmissionRefusal) {
        self.failures.push(GateFailure {
            gate,
            code: refusal.code(),
            detail: refusal.to_string(),
            refusal: Some(refusal.clone()),
        });
    }

    fn fail(&mut self, gate: Gate, code: &'static str, detail: String) {
        self.failures.push(GateFailure {
            gate,
            code,
            detail,
            refusal: None,
        });
    }

    fn skip(&mut self, gates: &[Gate]) {
        self.skipped.extend_from_slice(gates);
    }

    fn warn(&mut self, warning: &'static str) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    fn finish(self, launch: Option<Launch>, rejected_manifest: Option<String>) -> Evaluation {
        let (outcome, code) = match (self.failures.first(), self.held) {
            (Some(first), _) => (Outcome::Refused, Some(first.code)),
            (None, true) => (Outcome::Held, Some(CODE_HELD)),
            (None, false) => (Outcome::Accepted, None),
        };
        Evaluation {
            disposition: Disposition {
                outcome,
                code,
                warnings: self.warnings,
                failures: self.failures,
                skipped: self.skipped,
                effects: self.effects,
            },
            launch,
            foreign: None,
            rejected_manifest,
        }
    }
}

/// Evaluate every gate on `member`, in list order, and return the one disposition. Side-effect
/// free: nothing is written, nothing is started.
#[must_use]
pub fn evaluate(member: &Member, deps: &Deps<'_>) -> Evaluation {
    let mut run = Run {
        failures: Vec::new(),
        skipped: Vec::new(),
        warnings: Vec::new(),
        effects: Vec::new(),
        held: false,
    };
    let name = member.name.as_str();

    // Gate 1 — the installed package verifies (signature, vetting, compliance envelope) and its
    // component comes back held.
    let verified = maos_registry::install::verify_installed_launch(
        name,
        &member.manifest,
        deps.crypto.provider.as_ref(),
        deps.crypto.name,
        &|id| {
            deps.providers
                .and_then(|catalog| catalog.get(id))
                .map(|provider| provider.endpoint.as_str())
        },
    );
    let launch = match verified {
        Ok(launch) => launch,
        Err(error) => {
            run.refuse(
                Gate::VerifyInstalledLaunch,
                &AdmissionRefusal::from_registry_error(&*error),
            );
            run.skip(&Gate::ALL[1..]);
            return run.finish(None, None);
        }
    };
    let (text, publisher, held) = (launch.manifest_toml, launch.publisher, launch.component);

    // Gate 2 — the anchored publisher pin (independent of the manifest gates).
    if let Err(refusal) = crate::installed_spirits::anchored_pin(name, &publisher, deps.pins) {
        run.refuse(Gate::PublisherPin, &refusal);
    }

    // Story 38.2 — a `container` or ACP package takes the foreign gates: no engine and no component, and nothing
    // past a failed publisher check.
    if let Ok(root) = toml::from_str::<toml::Value>(&text) {
        if let Some(form) = gate::declared_form(&root) {
            let foreign = foreign_gates(&mut run, deps, name, &root, form, &text, publisher);
            let mut evaluation = run.finish(None, Some(text));
            // A held member has no artifact to launch.
            evaluation.foreign =
                foreign.filter(|_| evaluation.disposition.outcome == Outcome::Accepted);
            return evaluation;
        }
    }

    // Gate 3 — the manifest. Everything after it needs the gated manifest.
    let mut gated = match crate::admission::gate_manifest(&text, &|_| false) {
        Ok(gated) => gated,
        Err(refusal) => {
            run.refuse(Gate::GateManifest, &refusal);
            run.skip(&Gate::ALL[3..]);
            return run.finish(None, Some(text));
        }
    };
    gated.bind_registry_publisher(&publisher);
    if let Err(refusal) = gated.bind_guest_imports(deps.grants) {
        run.refuse(Gate::GateManifest, &refusal);
    }

    // Gate 4 — the launch artifact: the installed name is the signed manifest's, the Host has an
    // engine, and the held component matches the signed receipt.
    let artifact = launch_artifact(&mut run, deps, name, &gated, held);

    // Gates 5 to 11 — the admission gates that need no signed package.
    admission_gates(&mut run, deps, &gated);

    // Gate 12 — what the Host has recorded about the identity: a revocation list, a recorded
    // yank, an active hold.
    yank_disposition(
        &mut run,
        deps,
        &gated.spirit_id,
        &gated.class_section.version,
        &gated.class_section.name,
    );

    // Gate 13 — the runner compiles the component.
    match &artifact {
        Some(artifact) => {
            if let Err(refusal) = deps.compile.check(artifact) {
                run.fail(Gate::RunnerCompile, refusal.code, refusal.detail);
            }
        }
        None => run.skip(&[Gate::RunnerCompile]),
    }

    run.finish(
        Some(Launch {
            gated,
            manifest_toml: text,
            artifact,
        }),
        None,
    )
}

/// The gates a manifest cast member (a path, not an installed package) meets before a pid, in list
/// order: the manifest, then gates 5 to 11 ([`admission_gates`]). The verification, publisher-pin,
/// launch-artifact, yank and compile gates need a signed package or a held component and do not
/// apply; boot judges a manifest member with these same functions (story 35.8, D-35.8-19 A).
#[must_use]
pub fn evaluate_manifest(manifest_toml: &str, deps: &Deps<'_>) -> Evaluation {
    let mut run = Run {
        failures: Vec::new(),
        skipped: Vec::new(),
        warnings: Vec::new(),
        effects: Vec::new(),
        held: false,
    };
    let known_class = |name: &str| crate::admission::KNOWN_CLASS_NAMES.contains(&name);
    let gated = match crate::admission::gate_manifest(manifest_toml, &known_class) {
        Ok(gated) => gated,
        Err(refusal) => {
            run.refuse(Gate::GateManifest, &refusal);
            run.skip(&[
                Gate::ProviderPins,
                Gate::DeclaredSkills,
                Gate::ConsentRecipients,
                Gate::PromotionBus,
                Gate::ArchivedPredecessorMigrator,
                Gate::ModelProvenance,
                Gate::BudgetStanding,
            ]);
            return run.finish(None, Some(manifest_toml.to_owned()));
        }
    };
    admission_gates(&mut run, deps, &gated);
    run.finish(
        Some(Launch {
            gated,
            manifest_toml: manifest_toml.to_owned(),
            artifact: None,
        }),
        None,
    )
}

/// Gates 5 to 11: provider pins, declared skills, consent recipients, the promotion bus, the
/// archived-predecessor migrator, model provenance and budget standing. Each calls the function
/// boot calls and needs only the gated manifest, so a manifest cast member (no signed package) is
/// judged by these and an installed member by these after its package gates.
fn admission_gates(run: &mut Run, deps: &Deps<'_>, gated: &GatedManifest) {
    // Gates 5 to 8 — the early admission gates, each judged even when an earlier one failed.
    if let Err(refusal) = crate::admission::check_gated_pins(gated, deps.providers) {
        run.refuse(Gate::ProviderPins, &refusal);
    }
    if let Err(refusal) = crate::admission::check_declared_skills(gated, deps.log) {
        run.refuse(Gate::DeclaredSkills, &refusal);
    }
    if let Err(refusal) = crate::admission::check_consent_recipients(gated, deps.known_recipient) {
        run.refuse(Gate::ConsentRecipients, &refusal);
    }
    if gated.intent_promotion_set.is_some() && !deps.promotion_bus {
        run.refuse(
            Gate::PromotionBus,
            &AdmissionRefusal::Admission {
                detail: "intent promotion bus unavailable".into(),
            },
        );
    }

    // Gate 9 — FR11: a cross-major successor of an archived predecessor declares a migrator.
    if let Err(refusal) = crate::admission::refuse_without_migrator(deps.archive_root, gated) {
        run.refuse(Gate::ArchivedPredecessorMigrator, &refusal);
    }

    // Gate 10 — model provenance; the row boot journals comes back as an effect.
    match crate::admission::check_model_provenance(gated) {
        Ok(Some(record)) => run.effects.push(Effect::ModelProvenance(record)),
        Ok(None) => {}
        Err(refusal) => run.refuse(Gate::ModelProvenance, &refusal),
    }

    // Gate 11 — budget standing.
    budget_standing(
        run,
        deps.budget.standing(&gated.spirit_id),
        &gated.spirit_id,
    );
}

/// Gate 11's disposition of `standing`.
fn budget_standing(run: &mut Run, standing: crate::budget_gate::Standing, subject: &str) {
    match standing {
        crate::budget_gate::Standing::Budgeted => {}
        crate::budget_gate::Standing::Unbudgeted => {
            run.warn(WARNING_UNBUDGETED);
            run.effects.push(Effect::Unbudgeted {
                subject: subject.to_owned(),
            });
        }
        crate::budget_gate::Standing::Refused => run.refuse(
            Gate::BudgetStanding,
            &AdmissionRefusal::BudgetAbsent {
                subject: subject.to_owned(),
            },
        ),
    }
}

/// The gates of a foreign package, in list order: its declaration (`gate_manifest`), every foreign check
/// (`launch_artifact`), budget and the recorded yank disposition. The admission gates of Spirit sections and the
/// component compile have nothing to judge.
fn foreign_gates(
    run: &mut Run,
    deps: &Deps<'_>,
    name: &str,
    root: &toml::Value,
    form: ForeignForm,
    text: &str,
    publisher: [u8; 32],
) -> Option<Box<ForeignLaunchArtifact>> {
    if !run.failures.is_empty() {
        run.skip(&Gate::ALL[2..]);
        return None;
    }
    let declared = match gate::declare(root, form) {
        Ok(declared) => declared,
        Err(refusal) => {
            run.fail(Gate::GateManifest, refusal.code, refusal.detail);
            run.skip(&Gate::ALL[3..]);
            return None;
        }
    };
    let (id, version) = (declared.spirit_id.clone(), declared.version.clone());
    let admitted = match deps.foreign {
        _ if id != name => Err((
            gate::CODE_MANIFEST,
            "installed name differs from signed manifest".to_owned(),
        )),
        None => Err((
            gate::CODE_AGENTS_OFF,
            "foreign_agents is not true on this Host".to_owned(),
        )),
        Some(foreign) => gate::admit(
            declared,
            text,
            publisher,
            foreign,
            deps.budget,
            deps.crypto.provider.as_ref(),
        )
        .map_err(|refusal| (refusal.code, refusal.detail)),
    };
    let artifact = match admitted {
        Ok(artifact) => Some(Box::new(artifact)),
        Err((code, detail)) => {
            run.fail(Gate::LaunchArtifact, code, detail);
            None
        }
    };
    let standing = artifact
        .as_ref()
        .map_or_else(|| deps.budget.standing(&id), |artifact| artifact.budget);
    budget_standing(run, standing, &id);
    yank_disposition(run, deps, &id, &version, &id);
    if !run.failures.is_empty() {
        return None;
    }
    artifact
}

#[cfg(feature = "wasm-host")]
fn launch_artifact(
    run: &mut Run,
    deps: &Deps<'_>,
    name: &str,
    gated: &GatedManifest,
    held: Option<maos_registry::install::VerifiedLaunchComponent>,
) -> Option<Artifact> {
    let refuse = |run: &mut Run, refusal: AdmissionRefusal| {
        run.refuse(Gate::LaunchArtifact, &refusal);
        None
    };
    if gated.spirit_id != name {
        return refuse(
            run,
            AdmissionRefusal::ClassBuild {
                detail: "installed name differs from signed manifest".into(),
            },
        );
    }
    if !deps.wasm_engine {
        return refuse(run, AdmissionRefusal::WasmEngineOff);
    }
    let Some(component) = held else {
        return refuse(
            run,
            AdmissionRefusal::ClassBuild {
                detail: "installed component has no verified held artifact".into(),
            },
        );
    };
    match crate::spirit_session::LaunchArtifact::from_verified(component, gated) {
        Ok(artifact) => Some(artifact),
        Err(error) => refuse(
            run,
            AdmissionRefusal::ClassBuild {
                detail: error.to_string(),
            },
        ),
    }
}

#[cfg(not(feature = "wasm-host"))]
fn launch_artifact(
    run: &mut Run,
    _deps: &Deps<'_>,
    name: &str,
    gated: &GatedManifest,
    _held: Option<maos_registry::install::VerifiedLaunchComponent>,
) -> Option<Artifact> {
    let refusal = if gated.spirit_id != name {
        AdmissionRefusal::ClassBuild {
            detail: "installed name differs from signed manifest".into(),
        }
    } else {
        AdmissionRefusal::WasmEngineOff
    };
    run.refuse(Gate::LaunchArtifact, &refusal);
    None
}

fn yank_disposition(run: &mut Run, deps: &Deps<'_>, id: &str, version: &str, class: &str) {
    let mut revoked = false;
    let mut unavailable: Option<String> = None;
    match deps.revocations.revoked(class, version) {
        Ok(hit) => revoked |= hit,
        Err(why) => unavailable = Some(format!("revocation list: {why}")),
    }
    match deps.yanks.latest(id, version) {
        Ok(Some(YankRecord::AutoRevokeRequested)) => revoked = true,
        Ok(Some(YankRecord::Warned)) => run.warn(WARNING_YANKED),
        // A quarantine outcome's effect is the durable hold the hold reader finds.
        Ok(Some(YankRecord::QuarantineRequested) | None) => {}
        Err(why) => unavailable = unavailable.or(Some(format!("yank records: {why}"))),
    }
    match deps.holds.is_held(id, version) {
        Ok(held) => run.held |= held,
        Err(why) => unavailable = unavailable.or(Some(format!("quarantine holds: {why}"))),
    }
    if revoked {
        run.fail(
            Gate::YankDisposition,
            CODE_REVOKED,
            format!("{id}@{version} is revoked"),
        );
    } else if let Some(why) = unavailable {
        run.fail(Gate::YankDisposition, CODE_GATE_UNAVAILABLE, why);
    }
}

// --- the readers boot and preflight use over a Host's files ---------------------------------

/// The holds of `quarantine/holds.json`, read once.
pub struct FileHolds(Result<Vec<crate::quarantine::Hold>, String>);

impl FileHolds {
    /// Read the store at `path` (`None`: no home, no holds). A damaged store is kept as the
    /// error every member then reports as `launch_gate_unavailable`.
    #[must_use]
    pub fn read(path: Option<&Path>) -> Self {
        Self(crate::quarantine::read_holds(path).map_err(|error| error.to_string()))
    }
}

impl HoldReader for FileHolds {
    fn is_held(&self, spirit_id: &str, version: &str) -> Result<bool, String> {
        match &self.0 {
            Ok(holds) => Ok(holds
                .iter()
                .any(|hold| hold.spirit_id == spirit_id && hold.version == version)),
            Err(why) => Err(why.clone()),
        }
    }
}

/// The `registry-yank-policy` rows of the Host's log, read once; the latest row of an identity
/// wins (D-35.7-05 A).
pub struct LogYanks(Result<BTreeMap<(String, String), YankRecord>, String>);

/// The intent the yank runtime writes its durable record under.
const YANK_ROW_INTENT: &str = "registry-yank-policy";

impl LogYanks {
    /// Read the rows through `log` (opened read-only by the caller).
    #[must_use]
    pub fn read(log: &TransparencyLogAdapter) -> Self {
        Self(Self::collect(log))
    }

    fn collect(
        log: &TransparencyLogAdapter,
    ) -> Result<BTreeMap<(String, String), YankRecord>, String> {
        let rows = log
            .query_frames(FrameFilter {
                kind: Some(FrameKind::SpiritRevoked),
                intent: Some(YANK_ROW_INTENT.into()),
                order_by_insertion: true,
                ..FrameFilter::default()
            })
            .map_err(|error| error.to_string())?;
        let mut latest = BTreeMap::new();
        for row in rows {
            let payload: serde_json::Value = serde_json::from_slice(&row.payload_redacted)
                .map_err(|error| format!("a yank policy row is not JSON: {error}"))?;
            let field = |key: &str| {
                payload
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| format!("a yank policy row has no {key}"))
            };
            let record = match field("outcome")? {
                "warned" => YankRecord::Warned,
                "quarantine-requested" => YankRecord::QuarantineRequested,
                "auto-revoke-requested" => YankRecord::AutoRevokeRequested,
                other => return Err(format!("a yank policy row names outcome '{other}'")),
            };
            latest.insert(
                (field("spirit_id")?.to_owned(), field("version")?.to_owned()),
                record,
            );
        }
        Ok(latest)
    }
}

impl YankReader for LogYanks {
    fn latest(&self, spirit_id: &str, version: &str) -> Result<Option<YankRecord>, String> {
        match &self.0 {
            Ok(latest) => Ok(latest
                .get(&(spirit_id.to_owned(), version.to_owned()))
                .copied()),
            Err(why) => Err(why.clone()),
        }
    }
}

/// The CRL file the revocation poller reads (`<crl dir>/latest.signed.json`), parsed and verified
/// once with the poller's own parser and trust anchor. A file that is present and cannot be
/// verified is an error, never "no list" (INV-5).
pub struct CrlFile(Result<Option<maos_domain::revocation::SignedRevocationList>, String>);

impl CrlFile {
    /// Read `dir`'s list. `trust_anchor` is `MAOS_CRL_TRUST_ANCHOR_PUB_HEX`, decoded.
    #[must_use]
    pub fn read(
        dir: &Path,
        trust_anchor: Option<&[u8]>,
        crypto: &dyn maos_domain::ports::CryptoProvider,
    ) -> Self {
        let path = dir.join("latest.signed.json");
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self(Ok(None)),
            Err(error) => return Self(Err(format!("{}: {error}", path.display()))),
        };
        Self(match trust_anchor {
            None => Err(format!(
                "{} is present but MAOS_CRL_TRUST_ANCHOR_PUB_HEX is unset",
                path.display()
            )),
            Some(anchor) => maos_kernel_core::revocation::parse_signed_crl(&bytes, anchor, crypto)
                .map(Some)
                .map_err(|error| format!("{}: {error}", path.display())),
        })
    }
}

impl RevocationReader for CrlFile {
    fn revoked(&self, class: &str, version: &str) -> Result<bool, String> {
        let Some(crl) = self.0.as_ref().map_err(Clone::clone)? else {
            return Ok(false);
        };
        for entry in crl
            .entries
            .iter()
            .filter(|entry| entry.spirit_class == class)
        {
            let contained =
                maos_kernel_core::revocation::semver_range_contains(version, &entry.version_range)
                    .map_err(|error| error.to_string())?;
            if contained {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// The compile gate of a Host that has no runner to compile with. The launch-artifact gate
/// refuses `wasm_engine_off` first in such a Host, so this is only ever reached if that order
/// changes; it then refuses rather than admits (INV-5).
pub struct NoRunner;

impl CompileCheck for NoRunner {
    fn check(&self, _artifact: &Artifact) -> Result<(), CompileRefusal> {
        Err(CompileRefusal {
            code: CODE_GATE_UNAVAILABLE,
            detail: "no maos-wasm-runner is available to compile with".into(),
        })
    }
}

/// The holds a booting Host keeps in memory (the store it re-applies fences from). Boot reads the
/// gate it already owns; `maos preflight`, which has no gate, reads the file ([`FileHolds`]).
pub struct GateHolds<'a>(pub Option<&'a crate::quarantine::QuarantineGate>);

impl HoldReader for GateHolds<'_> {
    fn is_held(&self, spirit_id: &str, version: &str) -> Result<bool, String> {
        Ok(self.0.is_some_and(|gate| {
            gate.holds_for(spirit_id)
                .iter()
                .any(|hold| hold.version == version)
        }))
    }
}
