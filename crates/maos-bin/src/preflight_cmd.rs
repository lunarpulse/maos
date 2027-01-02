#![cfg(feature = "network")]

//! `maos preflight --config <host.toml> [--installed <name> | --package <signed-package.json>]`
//! (story 35.7, AD-23, C-7): the launch gate list installed boot runs, evaluated over a Host file's
//! cast without starting anything.
//!
//! The Host file is resolved by the function `maos serve` resolves it with
//! ([`crate::host_config::resolve_for_serve`]: load, overlay, older-file reconciliation, cast
//! selection), so a bad file is refused with the same `host_config_*` code and exit 78. Every
//! store is opened read-only, no exclusive lock is taken, no log row is written, no network
//! connection is opened and no name is resolved: the Host's data root and registry root are
//! byte-identical afterwards.
//!
//! The output is one JSON document, schema [`SCHEMA`]: the Host file and `members` in boot order,
//! each `{name, version, source, requested, outcome, code, warnings, failures: [{gate, code}],
//! skipped}`. The exit code is [`EXIT_ACCEPTED`] when every requested member is accepted (every
//! member, when none is requested), [`EXIT_NOT_ACCEPTED`] when one is held or refused, and
//! [`EXIT_UNREADABLE`] when an input could not be read. A Host file `maos serve` would refuse
//! exits [`EXIT_HOST_FILE`].
//!
//! `--installed <name>` names an installed Spirit: in the cast it is evaluated in its place, outside
//! it, last (D-35.7-12 A). `--package <file>` installs a `SignedPackage` JSON offline into a
//! scratch registry root seeded read-only from the Host's registry state and evaluates it in the
//! place of the cast member it names, or last (D-35.7-11 A). The scratch root is removed on exit.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use maos_domain::ports::SecretStore;

use crate::launch_preflight::{
    evaluate, CompileCheck, CrlFile, Deps, Disposition, FileHolds, LogYanks, Member, NoRunner,
    Outcome,
};

/// The schema of the document `maos preflight` prints.
pub const SCHEMA: &str = "maos.preflight.v1";
/// Every requested member is accepted.
pub const EXIT_ACCEPTED: i32 = 0;
/// A requested member is held or refused.
pub const EXIT_NOT_ACCEPTED: i32 = 1;
/// An input could not be read or the package could not be installed.
pub const EXIT_UNREADABLE: i32 = 2;
/// The Host file (or a setting it feeds) is refused, as `maos serve` refuses it.
pub const EXIT_HOST_FILE: i32 = 78;

pub const USAGE: &str = "usage: maos preflight --config <host.toml> [--installed <name> | --package <signed-package.json> | --upgrade]";

/// Parsed arguments.
#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub config: PathBuf,
    pub installed: Option<String>,
    pub package: Option<PathBuf>,
    /// `--upgrade` (story 35.8): the upgrade report over the whole Host file.
    pub upgrade: bool,
}

/// Parse argv after the verb.
///
/// # Errors
/// An unknown or repeated argument, a missing value, no `--config`, both `--installed` and
/// `--package`, or `--upgrade` with either (D-35.8-17 A: one question per run).
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let (mut config, mut installed, mut package) = (None, None, None);
    let mut upgrade = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        let mut value = |what: &str| {
            inline
                .clone()
                .or_else(|| it.next().cloned())
                .filter(|value| !value.starts_with("--"))
                .ok_or_else(|| format!("{flag} requires {what}"))
        };
        let taken = match flag {
            "--config" => config
                .replace(PathBuf::from(value("a Host file path")?))
                .is_some(),
            "--installed" => installed
                .replace(value("an installed Spirit name")?)
                .is_some(),
            "--package" => package
                .replace(PathBuf::from(value("a signed package file")?))
                .is_some(),
            "--upgrade" if inline.is_none() => std::mem::replace(&mut upgrade, true),
            other => return Err(format!("unknown argument '{other}'")),
        };
        if taken {
            return Err(format!("{flag} given twice"));
        }
    }
    if installed.is_some() && package.is_some() {
        return Err("--installed and --package name one member each: give one".into());
    }
    if upgrade && (installed.is_some() || package.is_some()) {
        return Err(
            "--upgrade reports the whole Host: it takes neither --installed nor --package".into(),
        );
    }
    Ok(Args {
        config: config.ok_or("--config <host.toml> is required")?,
        installed,
        package,
        upgrade,
    })
}

/// Where a member came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A member of the Host file's cast.
    Cast,
    /// An installed Spirit outside the cast, asked for with `--installed`.
    Installed,
    /// The `--package` (alone, or in the place of the cast member it names).
    Package,
    /// A manifest cast member (a path, not an installed package), upgrade report only.
    Manifest,
}

impl Source {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cast => "cast",
            Self::Installed => "installed",
            Self::Package => "package",
            Self::Manifest => "manifest",
        }
    }
}

/// One evaluated member.
#[derive(Debug)]
pub struct MemberReport {
    pub name: String,
    /// `None` when the member did not verify far enough to read its version.
    pub version: Option<String>,
    pub source: Source,
    pub requested: bool,
    pub disposition: Disposition,
    /// What the gated manifest says, for the upgrade report's fix lines; `None` when the member
    /// did not get as far as a manifest.
    pub facts: Option<LaunchFacts>,
}

/// The parts of a gated manifest the upgrade report's fix lines read.
#[derive(Debug, Clone)]
pub struct LaunchFacts {
    /// The signed package's publisher key (installed members).
    pub publisher: Option<[u8; 32]>,
    /// The Spirit id its budget is kept under.
    pub spirit_id: String,
    /// `(provider id, provider_endpoint_pin)` of the primary and fallback providers.
    pub provider_pins: Vec<(String, Option<String>)>,
}

impl LaunchFacts {
    pub(crate) fn of(gated: &crate::admission::GatedManifest) -> Self {
        Self {
            publisher: gated.publisher,
            spirit_id: gated.spirit_id.clone(),
            provider_pins: gated
                .providers
                .iter()
                .flat_map(|providers| {
                    std::iter::once(&providers.primary).chain(&providers.fallback)
                })
                .map(|config| (config.id.clone(), config.provider_endpoint_pin.clone()))
                .collect(),
        }
    }
}

/// What the run evaluated, in boot order.
#[derive(Debug)]
pub struct Report {
    pub host_file: PathBuf,
    /// `host_file_unprotected` line when the Host file fails the installer rule and sets a key
    /// that can weaken a control; names keys, never values.
    pub host_file_finding: Option<String>,
    /// Story 43.14 — the policy tool or its solver is absent, unsupported here, or not the pinned one.
    pub policy_tool_finding: Option<crate::policy_gate::InstallationFinding>,
    pub members: Vec<MemberReport>,
}

/// A run that could not produce a report: the exit code and the line to print.
#[derive(Debug)]
pub struct Failure {
    pub exit: i32,
    pub message: String,
}

fn unreadable(message: impl Into<String>) -> Failure {
    Failure {
        exit: EXIT_UNREADABLE,
        message: message.into(),
    }
}

fn setting(message: impl Into<String>) -> Failure {
    Failure {
        exit: EXIT_HOST_FILE,
        message: message.into(),
    }
}

impl Report {
    /// The exit code the report gives: over the requested members, or every member when none is.
    #[must_use]
    pub fn exit_code(&self) -> i32 {
        let any_requested = self.members.iter().any(|member| member.requested);
        let accepted = self
            .members
            .iter()
            .filter(|member| member.requested || !any_requested)
            .all(|member| member.disposition.outcome == Outcome::Accepted);
        let wrong_solver = self
            .policy_tool_finding
            .as_ref()
            .is_some_and(|finding| finding.failure);
        if accepted && !wrong_solver {
            EXIT_ACCEPTED
        } else {
            EXIT_NOT_ACCEPTED
        }
    }

    /// The `maos.preflight.v1` document.
    #[must_use]
    pub fn document(&self) -> serde_json::Value {
        let members: Vec<serde_json::Value> = self
            .members
            .iter()
            .map(|member| {
                let disposition = &member.disposition;
                serde_json::json!({
                    "name": member.name,
                    "version": member.version,
                    "source": member.source.as_str(),
                    "requested": member.requested,
                    "outcome": disposition.outcome.as_str(),
                    "code": disposition.code,
                    "warnings": disposition.warnings,
                    "failures": disposition.failures.iter().map(|failure| {
                        serde_json::json!({"gate": failure.gate.as_str(), "code": failure.code})
                    }).collect::<Vec<_>>(),
                    "skipped": disposition.skipped.iter().map(|gate| gate.as_str()).collect::<Vec<_>>(),
                })
            })
            .collect();
        serde_json::json!({
            "schema": SCHEMA,
            "host_file": self.host_file.display().to_string(),
            "host_file_finding": self.host_file_finding,
            "policy_tool_finding": self.policy_tool_finding.as_ref().map(|finding| serde_json::json!({
                "code": finding.code,
                "subject": finding.subject,
                "fix": finding.fix,
            })),
            "members": members,
        })
    }
}

/// Entry for the dispatcher: parse, run on a dedicated thread (so no runtime nests inside the
/// network build's `#[tokio::main]`), print the document, return the exit code.
pub fn run_main(args: &[String]) -> i32 {
    let args = match parse_args(args) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("maos preflight: {message}\n{USAGE}");
            return EXIT_UNREADABLE;
        }
    };
    let worker = std::thread::Builder::new()
        .name("maos-preflight".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let outcome = if args.upgrade {
                run_upgrade(&args, None).map(|report| (report.document(), report.exit_code()))
            } else {
                run(&args).map(|report| (report.document(), report.exit_code()))
            };
            match outcome {
                Ok((document, code)) => {
                    println!("{document}");
                    code
                }
                Err(failure) => {
                    eprintln!("maos preflight: {}", failure.message);
                    failure.exit
                }
            }
        });
    match worker.map(|handle| handle.join()) {
        Ok(Ok(code)) => code,
        _ => {
            eprintln!("maos preflight: stopped unexpectedly; no verdict was produced");
            EXIT_UNREADABLE
        }
    }
}

/// What one Host file resolves to and the read-only handles every gate list reads: built once per
/// run, by the same functions `maos serve` builds them with.
pub struct HostRun<'a> {
    pub resolved: &'a crate::host_config::ResolvedHost,
    pub deps: &'a Deps<'a>,
    pub budget: &'a crate::budget_gate::BudgetGate,
    pub declarations: &'a maos_domain::outbound_declaration::Declarations,
    /// Set when provider credentials were judged from the environment only because the configured
    /// secrets backend cannot be read without a connection (`--upgrade` with `encrypted-file`).
    pub secrets_unread: Option<&'static str>,
    /// Set under `--upgrade` when `MAOS_INFERENCE_MODE=live` finds no provider to answer: boot
    /// refuses that, and the report names it as a finding instead of stopping.
    pub live_unavailable: bool,
    package: Option<maos_domain::ports::registry::SignedPackage>,
}

/// Resolve the Host file and build the gate list's dependencies the way boot does, then run `f`
/// over them. Nothing here writes: every store is opened read-only.
fn with_host<T>(
    config: &Path,
    package: Option<&Path>,
    upgrade: bool,
    f: impl FnOnce(&HostRun<'_>) -> Result<T, Failure>,
) -> Result<T, Failure> {
    // The upgrade report lists an `audit_keep_days` below the floor as a finding; every other
    // refusal is boot's own.
    let resolved = if upgrade {
        crate::host_config::resolve_for_report(config)
    } else {
        crate::host_config::resolve_for_serve(config)
    }
    .map_err(|error| setting(error.to_string()))?;
    let package = package.map(read_package).transpose()?;

    // Everything below is resolved once, the way boot resolves it, after the Host file's overlay.
    let home = maos_domain::operator_door::maos_home()
        .map_err(|error| setting(format!("cannot resolve the MAOS home: {error}")))?;
    let crypto = crate::crypto_provider::select(home.as_deref()).map_err(setting)?;
    let setting_error = |why: String| {
        setting(format!(
            "{}: {why}",
            crate::host_config::HostConfigKind::Setting.as_str()
        ))
    };
    let budget = crate::budget_gate::BudgetGate::from_env().map_err(&setting_error)?;
    let pins = crate::publisher_trust::PublisherPins::from_env()
        .map_err(|why| setting_error(why.to_string()))?;
    let declarations = crate::outbound_io::declarations_from_env()
        .map_err(|why| setting_error(why.to_string()))?;
    let (catalog, secrets_unread, live_unavailable) =
        provider_catalog(&declarations, home.as_deref(), upgrade)?;
    crate::admission::declare_manifest_ids(
        resolved
            .config
            .manifest_entries()
            .into_iter()
            .map(|entry| PathBuf::from(entry.manifest)),
    );

    let log_path = crate::host_paths::transparency_log_path().map_err(unreadable)?;
    // An unreadable path is an error, never an empty log: its recorded yanks would vanish.
    let log_present = log_path
        .try_exists()
        .map_err(|error| unreadable(format!("{}: {error}", log_path.display())))?;
    let log = if log_present {
        maos_kernel_core::iac::TransparencyLogAdapter::open_read_only(&log_path)
            .map_err(|error| unreadable(format!("{}: {error}", log_path.display())))?
    } else {
        // A Host that never booted has no log: no yank rows, no approvals.
        maos_kernel_core::iac::TransparencyLogAdapter::open_in_memory(0)
    };
    let holds = FileHolds::read(
        crate::quarantine::QuarantineGate::default_path()
            .map_err(|error| unreadable(format!("quarantine store path: {error}")))?
            .as_deref(),
    );
    let yanks = LogYanks::read(&log);
    let anchor = std::env::var("MAOS_CRL_TRUST_ANCHOR_PUB_HEX")
        .ok()
        .map(|encoded| {
            hex::decode(encoded).map_err(|error| {
                setting_error(format!("invalid MAOS_CRL_TRUST_ANCHOR_PUB_HEX: {error}"))
            })
        })
        .transpose()?;
    let revocations = CrlFile::read(
        &maos_domain::revocation::default_crl_dir(),
        anchor.as_deref(),
        crypto.provider.as_ref(),
    );
    let (runner, compile) = runner_compile();
    let known = |id: &str| crate::admission::host_knows(id, &|_| false);
    let archive_root = maos_audit::default_archive_dir();
    let foreign =
        crate::foreign::gate::ForeignDeps::of_host(resolved.config.foreign_grants(), &declarations);
    let deps = Deps {
        crypto: &crypto,
        pins: &pins,
        providers: Some(&catalog),
        log: &log,
        known_recipient: &known,
        promotion_bus: true,
        wasm_engine: runner,
        archive_root: &archive_root,
        budget: &budget,
        holds: &holds,
        yanks: &yanks,
        revocations: &revocations,
        compile: &*compile,
        foreign: foreign.as_ref(),
        grants: resolved.config.foreign_grants(),
    };
    f(&HostRun {
        resolved: &resolved,
        deps: &deps,
        budget: &budget,
        declarations: &declarations,
        secrets_unread,
        live_unavailable,
        package,
    })
}

/// Evaluate the cast (and the requested member) of `args`' Host file.
///
/// # Errors
/// A [`Failure`] naming the exit code and the line to print.
pub fn run(args: &Args) -> Result<Report, Failure> {
    with_host(&args.config, args.package.as_deref(), false, |host| {
        evaluate_members(args, host)
    })
}

/// The upgrade report over `args`' Host file (story 35.8): the cast's members, every configured
/// endpoint, Worker price rows and unbudgeted subjects. `resolver` replaces every class's own
/// name resolver (tests); `None` resolves names the way boot does.
///
/// # Errors
/// A [`Failure`] naming the exit code and the line to print.
pub fn run_upgrade(
    args: &Args,
    resolver: Option<Arc<dyn maos_domain::outbound::ResolveHost>>,
) -> Result<crate::upgrade_report::UpgradeReport, Failure> {
    with_host(&args.config, None, true, |host| {
        let report = evaluate_members(args, host)?;
        Ok(crate::upgrade_report::build(
            crate::upgrade_report::Inputs {
                host,
                host_file: &args.config,
                installed: report,
                resolver,
            },
        ))
    })
}

fn evaluate_members(args: &Args, host: &HostRun<'_>) -> Result<Report, Failure> {
    let (resolved, deps) = (host.resolved, host.deps);
    // The members, in boot order: the cast's installed members (the package in the place of the
    // member it names), then a requested installed Spirit outside the cast, then a package that
    // names no cast member.
    let scratch = match &host.package {
        Some(package) => Some(install_scratch(package)?),
        None => None,
    };
    let package_member = scratch.as_ref().map(|(_, member)| member);
    let mut plan: Vec<(String, PathBuf, Source, bool)> = Vec::new();
    for (name, manifest) in &resolved.installed {
        match package_member.filter(|member| &member.name == name) {
            Some(member) => {
                plan.push((name.clone(), member.manifest.clone(), Source::Package, true))
            }
            None => plan.push((
                name.clone(),
                manifest.clone(),
                Source::Cast,
                args.installed.as_deref() == Some(name.as_str()),
            )),
        }
    }
    if let Some(requested) = args.installed.as_deref() {
        if !plan.iter().any(|(name, ..)| name == requested) {
            let (name, manifest) = resolved
                .inventory
                .iter()
                .find(|(name, _)| name == requested)
                .ok_or_else(|| {
                    unreadable(format!(
                        "installed spirit '{requested}' is not in the registry"
                    ))
                })?;
            plan.push((name.clone(), manifest.clone(), Source::Installed, true));
        }
    }
    if let Some(member) = package_member {
        if !plan.iter().any(|(name, ..)| *name == member.name) {
            plan.push((
                member.name.clone(),
                member.manifest.clone(),
                Source::Package,
                true,
            ));
        }
    }

    let members = plan
        .into_iter()
        .map(|(name, manifest, source, requested)| {
            let evaluation = evaluate(
                &Member {
                    name: name.clone(),
                    manifest,
                },
                deps,
            );
            MemberReport {
                version: evaluation
                    .launch
                    .as_ref()
                    .map(|launch| launch.gated.class_section.version.clone()),
                facts: evaluation
                    .launch
                    .as_ref()
                    .map(|launch| LaunchFacts::of(&launch.gated)),
                name,
                source,
                requested,
                disposition: evaluation.disposition,
            }
        })
        .collect();
    Ok(Report {
        host_file: args.config.clone(),
        host_file_finding: resolved.config.exposure().map(|exposure| exposure.line()),
        policy_tool_finding: policy_tool_finding(),
        members,
    })
}

/// What this installation cannot do with an operator policy.
pub(crate) fn policy_tool_finding() -> Option<crate::policy_gate::InstallationFinding> {
    use crate::policy_gate::{installation_finding, platform_key, Analyser, BOOT_ANALYSIS_TIMEOUT};
    installation_finding(
        &Analyser::from_environment(BOOT_ANALYSIS_TIMEOUT),
        &platform_key(),
    )
}

/// The compile gate and whether the Host has an engine: a runner next to this executable, as
/// `maos serve` finds it.
fn runner_compile() -> (bool, Box<dyn CompileCheck>) {
    #[cfg(feature = "wasm-host")]
    {
        let runner = std::env::current_exe().ok().map(|mut exe| {
            exe.pop();
            exe.push("maos-wasm-runner");
            exe
        });
        if let Some(runner) = runner.filter(|runner| runner.exists()) {
            return (
                true,
                Box::new(crate::launch_compile::RunnerCompile::new(runner)),
            );
        }
    }
    (false, Box::new(NoRunner))
}

/// The provider catalog boot judges pins against: built by the one function `maos serve` calls,
/// with the registered set settled as boot settles it (a keyless Host's placeholder driver, the
/// ids explicit replay answers).
fn provider_catalog(
    declarations: &maos_domain::outbound_declaration::Declarations,
    home: Option<&Path>,
    upgrade: bool,
) -> Result<
    (
        crate::admission::ProviderCatalog,
        Option<&'static str>,
        bool,
    ),
    Failure,
> {
    let (secrets, unread) = read_only_secrets(home, upgrade)?;
    let built = crate::provider_catalog::build(
        declarations,
        &secrets,
        crate::bounded_resolver::system(),
        std::env::var("MAOS_OLLAMA_URL").ok(),
        &mut |_| {},
    )
    .map_err(setting)?;
    let mut catalog = built.catalog;
    let mut registered: Vec<String> = built.drivers.keys().cloned().collect();
    if registered.is_empty() {
        registered.push("anthropic".into());
    }
    let mode = match std::env::var_os("MAOS_INFERENCE_MODE") {
        Some(value) => Some(value.into_string().map_err(|_| {
            setting(crate::inference_mode::InferenceModeError::NonUtf8Mode.to_string())
        })?),
        None => None,
    };
    let mut live_unavailable = false;
    let resolved = match crate::inference_mode::ResolvedInferenceMode::resolve(
        mode.as_deref(),
        std::env::var_os("MAOS_REPLAY_CASSETTE").map(PathBuf::from),
        std::env::var("MAOS_REPLAY_STRICT").as_deref() == Ok("1"),
        false,
        // Keys behind the encrypted store are unknown: the report never claims live mode fails.
        built.live_available || unread.is_some(),
    ) {
        Ok(resolved) => resolved,
        // The report lists boot's refusals instead of stopping at the first one.
        Err(crate::inference_mode::InferenceModeError::LiveProviderUnavailable) if upgrade => {
            live_unavailable = true;
            crate::inference_mode::ResolvedInferenceMode::Deterministic
        }
        Err(error) => return Err(setting(error.to_string())),
    };
    if matches!(
        resolved,
        crate::inference_mode::ResolvedInferenceMode::Replay { explicit: true, .. }
    ) {
        registered.extend(
            maos_providers::PROVIDER_IDS
                .iter()
                .map(|id| (*id).to_owned()),
        );
    }
    for (id, config) in &mut catalog {
        // Unknown credentials are not an unregistered provider: nothing is refused for them here.
        config.registered = unread.is_some() || registered.contains(id);
    }
    Ok((catalog, unread, live_unavailable))
}

/// Why `--upgrade` read provider keys from the environment only (encrypted-file backend).
pub const ENCRYPTED_FILE_UNREAD: &str = "MAOS_SECRETS_BACKEND=encrypted-file keeps provider keys \
behind the KMS, which the report does not unlock (it opens no connection), and boot reads no \
environment key beside it: which providers register, and the credential-dependent member checks, \
were not judged";

/// The credential store `maos serve` reads provider keys through, without its writes: the
/// environment, and on unix the OS keyring in front of it (the boot's promotion of an
/// environment credential into the keyring is a write and is not repeated). The encrypted-file
/// backend needs the configured KMS to unlock and is refused rather than guessed.
///
/// With `upgrade`, the encrypted-file backend does not end the report: the report's job is to list
/// every refusal, including the KMS endpoint's, so it continues over the environment's keys and
/// returns the reason they are the only ones read.
fn read_only_secrets(
    home: Option<&Path>,
    upgrade: bool,
) -> Result<(Arc<dyn SecretStore>, Option<&'static str>), Failure> {
    let env: Arc<dyn SecretStore> = Arc::new(maos_secrets::EnvSecretStore::new(
        maos_domain::ports::SecretKey::ALL
            .into_iter()
            .filter_map(|key| {
                let value = std::env::var(key.environment_variable()).ok()?;
                let value = value.trim();
                (!value.is_empty()).then(|| (key, value.to_owned()))
            }),
    ));
    let default_backend = if cfg!(unix) { "keyring" } else { "env" };
    let backend = std::env::var("MAOS_SECRETS_BACKEND")
        .unwrap_or_else(|_| default_backend.to_owned())
        .parse::<maos_secrets::Backend>()
        .map_err(|error| setting(format!("invalid MAOS_SECRETS_BACKEND: {error}")))?;
    match backend {
        maos_secrets::Backend::Env => Ok((env, None)),
        // Boot's encrypted store has no environment fallback: no environment key is counted.
        maos_secrets::Backend::EncryptedFile if upgrade => Ok((
            Arc::new(maos_secrets::EnvSecretStore::new(std::iter::empty())),
            Some(ENCRYPTED_FILE_UNREAD),
        )),
        maos_secrets::Backend::EncryptedFile => Err(unreadable(
            "MAOS_SECRETS_BACKEND=encrypted-file needs the configured KMS to unlock; \
             `maos preflight` cannot read provider keys through it",
        )),
        #[cfg(unix)]
        maos_secrets::Backend::Keyring => {
            let Some(home) = home else {
                return Ok((env, None));
            };
            let keyring = Arc::new(maos_secrets::KeyringSecretStore::for_home(home));
            if SecretStore::is_healthy(keyring.as_ref()) {
                let ignore: maos_secrets::FallbackObserver = Arc::new(|_, _| {});
                Ok((
                    Arc::new(maos_secrets::FallbackSecretStore::new(keyring, env, ignore)),
                    None,
                ))
            } else {
                Ok((env, None))
            }
        }
        #[cfg(not(unix))]
        maos_secrets::Backend::Keyring => {
            let _ = home;
            Err(setting(
                "MAOS_SECRETS_BACKEND=keyring is not available in this build",
            ))
        }
    }
}

/// The largest package file read: the runner's 64 MiB component limit after base64, with room for
/// the manifest and signatures.
pub const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;

fn read_package(path: &Path) -> Result<maos_domain::ports::registry::SignedPackage, Failure> {
    use std::io::Read;
    let file = std::fs::File::open(path)
        .map_err(|error| unreadable(format!("package {}: {error}", path.display())))?;
    let mut bytes = Vec::new();
    file.take(MAX_PACKAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(format!("package {}: {error}", path.display())))?;
    if bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(unreadable(format!(
            "package {} is larger than {MAX_PACKAGE_BYTES} bytes",
            path.display()
        )));
    }
    serde_json::from_slice(&bytes).map_err(|error| {
        unreadable(format!(
            "package {} is not a signed package: {error}",
            path.display()
        ))
    })
}

/// A scratch registry root, removed on drop.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A fresh scratch registry root, created in one step with mode 0700.
fn create_scratch_root() -> Result<Scratch, Failure> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let root = std::env::temp_dir().join(format!("maos-preflight-{}-{nanos}", std::process::id()));
    // Created with mode 0700 in one step: no window in which another user can enter it.
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&root).map_err(|error| {
        unreadable(format!("scratch registry root {}: {error}", root.display()))
    })?;
    Ok(Scratch(root))
}

fn install_scratch(
    package: &maos_domain::ports::registry::SignedPackage,
) -> Result<(Scratch, Member), Failure> {
    let scratch = create_scratch_root()?;
    let name = package.spirit_id.as_str();
    // The id comes from an untrusted file: it must be one safe path segment before any path is
    // built from it (the same rule the install applies).
    check_segment(name)
        .map_err(|why| unreadable(format!("package spirit id {name:?} is refused: {why}")))?;
    seed_scratch(
        &maos_domain::data_root::resolve("registry"),
        &scratch.0,
        name,
    )
    .map_err(|error| unreadable(format!("seed the scratch registry root: {error}")))?;
    let manifest = maos_registry::install::install_signed_package_offline(&scratch.0, package)
        .map_err(|error| unreadable(format!("package '{name}' is refused at install: {error}")))?;
    Ok((
        scratch,
        Member {
            name: name.to_owned(),
            manifest,
        },
    ))
}

/// One path segment of ASCII letters, digits and `._-+`, at most 128 bytes, not `.` or `..`:
/// `maos_registry::storage::path_segment`'s rule.
fn check_segment(segment: &str) -> Result<(), &'static str> {
    if segment.is_empty() || segment == "." || segment == ".." || segment.len() > 128 {
        return Err("it is not one path segment");
    }
    if !segment
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
    {
        return Err("it holds a character outside letters, digits and ._-+");
    }
    Ok(())
}

/// Copy the Host registry state the install-time checks read for `name` into the scratch root:
/// the publisher ledger and the Spirit's own installed generations. The Host root is only read.
fn seed_scratch(host: &Path, scratch: &Path, name: &str) -> std::io::Result<()> {
    let ledger = host.join("installed-pins.json");
    match std::fs::symlink_metadata(&ledger) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(symlink_refused(&ledger)),
        Ok(_) => {
            std::fs::copy(&ledger, scratch.join("installed-pins.json"))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    copy_tree(
        &host.join("installed").join(name),
        &scratch.join("installed").join(name),
    )
}

fn symlink_refused(path: &Path) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!(
            "{} is a symbolic link; the seed copy follows none",
            path.display()
        ),
    )
}

/// Regular files and directories only: a symbolic link in the Host registry is refused, never
/// followed.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(from) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(symlink_refused(from)),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    std::fs::create_dir_all(to)?;
    for entry in entries {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(symlink_refused(&entry.path()));
        } else if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| (*part).to_owned()).collect()
    }

    #[test]
    fn the_scratch_root_is_created_private() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = create_scratch_root().unwrap();
        let mode = std::fs::metadata(&scratch.0).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn only_one_safe_path_segment_is_a_spirit_id() {
        for bad in ["", ".", "..", "/abs", "../x", "a/b", "a\\b", "a b", "x\0y"] {
            assert!(check_segment(bad).is_err(), "{bad:?}");
        }
        assert!(check_segment(&"a".repeat(129)).is_err());
        assert!(check_segment("researcher-1.2_x+y").is_ok());
    }

    #[test]
    fn config_is_required_and_the_selectors_exclude_each_other() {
        assert!(parse_args(&argv(&[])).is_err());
        assert!(parse_args(&argv(&["--installed", "a"])).is_err());
        assert!(parse_args(&argv(&[
            "--config",
            "h.toml",
            "--installed",
            "a",
            "--package",
            "p"
        ]))
        .is_err());
        let parsed = parse_args(&argv(&["--config=h.toml", "--package", "p.json"])).unwrap();
        assert_eq!(parsed.config, PathBuf::from("h.toml"));
        assert_eq!(parsed.package, Some(PathBuf::from("p.json")));
    }

    #[test]
    fn a_repeated_or_valueless_flag_is_refused() {
        assert!(parse_args(&argv(&["--config", "a", "--config", "b"])).is_err());
        assert!(parse_args(&argv(&["--config"])).is_err());
        assert!(parse_args(&argv(&["--config", "--installed"])).is_err());
        assert!(parse_args(&argv(&["--config", "a", "--json"])).is_err());
    }
}
