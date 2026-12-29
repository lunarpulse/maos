#![cfg(feature = "network")]

//! `maos preflight --config <host.toml> --upgrade` (story 35.8, AD-23, C-7): every refusal v1.2.0
//! will give a Host, listed with its fix before the binaries are switched.
//!
//! The report reads the Host file as `maos serve` does and answers four questions over it, in one
//! document ([`SCHEMA`]):
//!
//! * `members`: each cast member's launch disposition, in boot order. An installed member is
//!   judged by story 7's gate list (`launch_preflight::evaluate`), a manifest member by the same
//!   functions that need no signed package (`launch_preflight::evaluate_manifest`, D-35.8-19 A).
//! * `endpoints`: every `(class, endpoint)` pair `outbound_io::configured_endpoints` returns,
//!   judged by the allowance and the resolver boot builds for that class
//!   (`outbound_io::Judge`), plus the Ollama default boot leaves unregistered (D-35.8-01 B).
//! * `workers`: for each budgeted Worker the Host file names, the models its grant binds and their
//!   price rows (`worker_spawn::worker_view`, the readers launch uses).
//! * `subjects`: every subject the Host starts, and whether the budget policy names it.
//!
//! Each problem is one finding `{section, subject, code, severity, fix}`; the exit rule is
//! story 7's (D-35.8-02 B): 1 when a member is held or refused or an endpoint or source fails,
//! 0 with warnings only. The report writes nothing and opens no connection; name resolution
//! through each class's own resolver is its only traffic. Boot's own decision stays
//! authoritative.
// maos-control: upgrade_report

use std::path::{Path, PathBuf};
use std::sync::Arc;

use maos_domain::outbound::{OutboundRefusal, ResolveHost};
use maos_domain::outbound_declaration::OutboundClass;

use crate::admission::AdmissionRefusal;
use crate::budget_gate::{Standing, CODE_ABSENT, SCHEMA1_WORKER_SUBJECT};
use crate::host_config::CastSpirit;
use crate::launch_preflight::{
    evaluate_manifest, Gate, GateFailure, Outcome, CODE_HELD, WARNING_UNBUDGETED,
};
use crate::outbound_io::{declaration_for, shown_endpoint as shown, Judge, McpRefusal};
use crate::preflight_cmd::{
    HostRun, LaunchFacts, MemberReport, Report, Source, EXIT_ACCEPTED, EXIT_NOT_ACCEPTED,
};

/// The schema of the document the upgrade report prints.
pub const SCHEMA: &str = "maos.preflight-upgrade.v1";

/// What the report does not decide (C-7 "authority").
pub const AUTHORITY: &str = "boot's own decision stays authoritative: this report observes it and \
decides nothing; name resolution and Host state may change before boot";

/// The code of a source the report could not read (a file or setting a Host reads at boot): a
/// failure, never a clean report (INV-5).
pub const SOURCE_UNREADABLE: &str = "report_source_unreadable";
/// The code of an `audit_keep_days` below the retention floor (boot refuses it, exit 78).
pub const AUDIT_KEEP_DAYS_BELOW_FLOOR: &str = "audit_keep_days_below_floor";
/// The code of a Worker manifest the Host file names that cannot be used as a Worker.
pub const WORKER_UNUSABLE: &str = "worker_manifest_unusable";
/// The code of the Ollama default boot leaves unregistered because it is not declared.
pub const OLLAMA_UNDECLARED: &str = "provider_endpoint_undeclared";
/// The code of an encrypted-file backend with no KMS configured (boot exits 78).
pub const SECRETS_KMS_MISSING: &str = "secrets_backend_requires_kms";
/// The failure of a secrets backend the report cannot read: what depends on provider credentials
/// was not judged.
pub const SECRETS_UNREAD: &str = "report_secrets_backend_unread";
/// The code of live inference mode with no provider to answer it (boot refuses it).
pub const LIVE_PROVIDER_UNAVAILABLE: &str = "inference_live_provider_unavailable";
/// The code of a registry configuration the Host's registry adapter refuses at boot.
pub const REGISTRY_REFUSED: &str = "registry_configuration_refused";
/// The warning of a budgeted Worker whose bound model's price row has no `max_output_tokens`.
pub const OUTPUT_CAP_UNBOUNDED: &str = "budget_output_cap_unbounded";
/// The warning of a granted provider no model of the Worker's grant is bound to.
pub const MODEL_UNBOUND: &str = "budget_model_unbound";
/// The warning of a bound model with no price row.
pub const UNPRICED: &str = "budget_unpriced";

/// The Ollama endpoint before v1.2.0: a name over plain `http`, which no declaration can admit.
const OLD_OLLAMA_DEFAULT: &str = "http://localhost:11434";

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// The Host (or a member of it) will refuse after the switch.
    Failure,
    /// A member starts held after the switch.
    Held,
    /// Nothing is refused; the operator may want to act.
    Warning,
}

impl Severity {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Failure => "failure",
            Self::Held => "held",
            Self::Warning => "warning",
        }
    }
}

/// One thing v1.2.0 will refuse or warn about, with the line that fixes it.
#[derive(Debug, Clone)]
pub struct Finding {
    pub section: &'static str,
    pub subject: String,
    pub code: &'static str,
    pub severity: Severity,
    pub fix: String,
}

/// One configured endpoint and what boot would do with it.
#[derive(Debug, Clone)]
pub struct EndpointRow {
    pub class: OutboundClass,
    pub endpoint: String,
    /// `None` when boot admits it.
    pub refused: Option<&'static str>,
}

/// One bound model of a budgeted Worker.
#[derive(Debug, Clone)]
pub struct BindingRow {
    pub provider: &'static str,
    pub model: Option<String>,
    pub priced: bool,
    pub output_cap: bool,
}

/// One Worker manifest the Host file names.
#[derive(Debug, Clone)]
pub struct WorkerRow {
    pub subject: String,
    pub manifest: String,
    pub budgeted: bool,
    pub bindings: Vec<BindingRow>,
}

/// One subject the Host starts and its standing against the budget policy.
#[derive(Debug, Clone)]
pub struct SubjectRow {
    pub subject: String,
    pub source: &'static str,
    pub standing: Standing,
}

/// The whole report.
#[derive(Debug)]
pub struct UpgradeReport {
    pub host_file: PathBuf,
    pub members: Vec<MemberReport>,
    pub endpoints: Vec<EndpointRow>,
    pub workers: Vec<WorkerRow>,
    pub subjects: Vec<SubjectRow>,
    pub findings: Vec<Finding>,
}

impl UpgradeReport {
    /// Story 7's rule (D-35.8-02 B): 1 when any member is held or refused or any endpoint or
    /// source fails, 0 with warnings only. (An unreadable input never gets here: it is exit 2.)
    #[must_use]
    pub fn exit_code(&self) -> i32 {
        if self
            .findings
            .iter()
            .any(|finding| finding.severity != Severity::Warning)
        {
            EXIT_NOT_ACCEPTED
        } else {
            EXIT_ACCEPTED
        }
    }

    /// The `maos.preflight-upgrade.v1` document.
    #[must_use]
    pub fn document(&self) -> serde_json::Value {
        let members: Vec<_> = self
            .members
            .iter()
            .map(|member| {
                let disposition = &member.disposition;
                serde_json::json!({
                    "name": member.name,
                    "version": member.version,
                    "source": member.source.as_str(),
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
        let endpoints: Vec<_> = self
            .endpoints
            .iter()
            .map(|row| {
                serde_json::json!({
                    "class": row.class.as_str(),
                    "endpoint": row.endpoint,
                    "outcome": if row.refused.is_some() { "refused" } else { "admitted" },
                    "code": row.refused,
                })
            })
            .collect();
        let workers: Vec<_> = self
            .workers
            .iter()
            .map(|row| {
                serde_json::json!({
                    "subject": row.subject,
                    "manifest": row.manifest,
                    "budgeted": row.budgeted,
                    "bindings": row.bindings.iter().map(|binding| serde_json::json!({
                        "provider": binding.provider,
                        "model": binding.model,
                        "priced": binding.priced,
                        "output_cap": binding.output_cap,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let subjects: Vec<_> = self
            .subjects
            .iter()
            .map(|row| {
                serde_json::json!({
                    "subject": row.subject,
                    "source": row.source,
                    "standing": match row.standing {
                        Standing::Budgeted => "budgeted",
                        Standing::Unbudgeted => "unbudgeted",
                        Standing::Refused => "refused",
                    },
                })
            })
            .collect();
        let findings: Vec<_> = self
            .findings
            .iter()
            .map(|finding| {
                serde_json::json!({
                    "section": finding.section,
                    "subject": finding.subject,
                    "code": finding.code,
                    "severity": finding.severity.as_str(),
                    "fix": finding.fix,
                })
            })
            .collect();
        serde_json::json!({
            "schema": SCHEMA,
            "host_file": self.host_file.display().to_string(),
            "authority": AUTHORITY,
            "members": members,
            "endpoints": endpoints,
            "workers": workers,
            "subjects": subjects,
            "findings": findings,
        })
    }
}

/// What the report is built from.
pub struct Inputs<'a> {
    pub host: &'a HostRun<'a>,
    pub host_file: &'a Path,
    /// The cast's installed members, evaluated by `preflight_cmd`.
    pub installed: Report,
    /// Replaces every class's name resolver (tests); `None` resolves as boot does.
    pub resolver: Option<Arc<dyn ResolveHost>>,
}

/// A Worker manifest the Host file names, read and parsed.
struct WorkerManifest {
    /// Where the Host file names it: the manifest path, or the cohort config's `worker_manifest`.
    label: String,
    source: &'static str,
    root: toml::Value,
}

/// Build the report. Reads files and the environment; writes nothing.
#[must_use]
pub fn build(inputs: Inputs<'_>) -> UpgradeReport {
    let Inputs {
        host,
        host_file,
        installed,
        resolver,
    } = inputs;
    let settings = crate::effective_settings::EffectiveSettings::from_process();
    let mut findings = Vec::new();
    // First in the list, and a failure: the retention floor is the refusal an upgraded Host meets
    // before anything else (OD-4 A). The decision is boot's own function, not a copy of it.
    if let Some(refusal) =
        crate::host_config::audit_keep_days_refusal(settings.get("MAOS_AUDIT_KEEP_DAYS"))
    {
        findings.push(Finding {
            section: "host_config",
            subject: "audit_keep_days".to_owned(),
            code: AUDIT_KEEP_DAYS_BELOW_FLOOR,
            severity: Severity::Failure,
            fix: format!(
                "{refusal}: serve refuses to start (exit 78); set `audit_keep_days = {floor}` or more in the [host] table (or MAOS_AUDIT_KEEP_DAYS={floor}), or remove the key and the variable to keep every audit segment",
                floor = maos_iac::adapter::transparency_log::KEEP_FLOOR_DAYS
            ),
        });
    }
    // Story 43.14 — a policy change cannot be approved without the analyser and its pinned solver.
    if let Some(found) = &installed.policy_tool_finding {
        findings.push(Finding {
            section: "policy",
            subject: found.subject.clone(),
            code: found.code,
            severity: if found.failure {
                Severity::Failure
            } else {
                Severity::Warning
            },
            fix: found.fix.clone(),
        });
    }
    let unreadable = |subject: &str, why: String| Finding {
        section: "sources",
        subject: subject.to_owned(),
        code: SOURCE_UNREADABLE,
        severity: Severity::Failure,
        fix: format!(
            "{why}; make the source readable (or unset the setting): an upgrade report never \
             treats a source it cannot read as clean"
        ),
    };

    // Manifest members and Worker manifests, from the cast in file order.
    let mut members = installed.members;
    let mut workers: Vec<WorkerManifest> = Vec::new();
    for spirit in host.resolved.config.cast() {
        let CastSpirit::Manifest(path) = spirit else {
            continue;
        };
        let label = path.display().to_string();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                findings.push(unreadable(
                    &label,
                    format!("the cast manifest cannot be read ({})", error.kind()),
                ));
                continue;
            }
        };
        match toml::from_str::<toml::Value>(&text) {
            Ok(root) if root.get("cli_wrapper").is_some() => workers.push(WorkerManifest {
                label,
                source: "cli_wrapper",
                root,
            }),
            _ => {
                let evaluation = evaluate_manifest(&text, host.deps);
                members.push(MemberReport {
                    version: evaluation
                        .launch
                        .as_ref()
                        .map(|launch| launch.gated.class_section.version.clone()),
                    facts: evaluation
                        .launch
                        .as_ref()
                        .map(|launch| LaunchFacts::of(&launch.gated)),
                    name: label,
                    source: Source::Manifest,
                    requested: false,
                    disposition: evaluation.disposition,
                });
            }
        }
    }

    // The Host's grants (Host-wide, D-35.8-05 A) and the sources the endpoint list reads.
    let (allowlist, grants_text) = match crate::worker_spawn::try_read_host_grants() {
        Ok(grants) => grants,
        Err(problem) => {
            findings.push(unreadable(
                "MAOS_HOST_GRANTS",
                format!(
                    "the host grants file {} is {} ({})",
                    problem.display, problem.what, problem.detail
                ),
            ));
            (
                maos_domain::host_grant::StaticHostGrantAllowlist::new(vec![
                    crate::worker_spawn::builtin_fixture_grant(),
                    crate::worker_spawn::builtin_probe_grant(),
                ]),
                None,
            )
        }
    };
    let mut worker_grants: Vec<maos_domain::host_grant::EgressDestination> = Vec::new();
    for grant in allowlist.grants() {
        for destination in &grant.permitted_egress_destinations {
            if !worker_grants.contains(destination) {
                worker_grants.push(destination.clone());
            }
        }
    }
    if let Some(path) = settings
        .get("MAOS_COHORT_DAEMON_CONFIG")
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        match crate::outbound_io::cohort_config(path) {
            Ok((_, Some(manifest))) => match read_toml(&manifest) {
                Ok(root) => workers.push(WorkerManifest {
                    label: manifest.display().to_string(),
                    source: "cohort worker_manifest",
                    root,
                }),
                Err(why) => findings.push(unreadable(
                    "MAOS_COHORT_DAEMON_CONFIG",
                    format!("its worker_manifest {} {why}", manifest.display()),
                )),
            },
            Ok((_, None)) => {}
            Err(why) => findings.push(unreadable(
                "MAOS_COHORT_DAEMON_CONFIG",
                format!("the cohort daemon config {why}"),
            )),
        }
    }
    let (registry_uri, registry_development_http, registry_config) =
        match maos_registry::install::operator_config() {
            Ok(config) => (
                Some(config.uri.clone()),
                config.security.development_http,
                Some(config),
            ),
            Err(error) => {
                findings.push(unreadable(
                    "operator registry configuration",
                    format!("the operator registry configuration is unusable ({error})"),
                ));
                (None, false, None)
            }
        };

    // Endpoints: every configured pair, judged by the class's own allowance and resolver.
    let a2a_allow_private = a2a_allow_private(host);
    let judge = Judge {
        settings: &settings,
        declarations: host.declarations,
        a2a_allow_private,
        registry_development_http,
        resolver,
    };
    let mut endpoints = Vec::new();
    // An MCP endpoint is judged by the server that names it: two servers may share a URL and
    // differ in their private-access flag.
    let mut mcp_reported: Vec<(&'static str, String)> = Vec::new();
    for row in judge.mcp_endpoints() {
        let refused = judge.vet_mcp(&row).err();
        let stem = row.server.env_stem();
        let code = match refused {
            Some(McpRefusal::Endpoint(refusal)) => {
                let mut finding = endpoint_finding(OutboundClass::Mcp, &row.endpoint, refusal);
                finding.subject = format!("{} (MCP server {stem})", finding.subject);
                findings.push(finding);
                Some(refusal.code())
            }
            // The refusal boot gives the server's configuration, once per server and setting.
            Some(McpRefusal::Server(refusal)) => {
                let key = (refusal.code, refusal.setting.clone());
                if !mcp_reported.contains(&key) {
                    findings.push(mcp_server_finding(&refusal, stem));
                    mcp_reported.push(key);
                }
                Some(refusal.code)
            }
            None => None,
        };
        endpoints.push(EndpointRow {
            class: OutboundClass::Mcp,
            endpoint: format!("{} (MCP server {stem})", shown(&row.endpoint)),
            refused: code,
        });
    }
    for (class, endpoint) in crate::outbound_io::configured_endpoints(
        &settings,
        Some(&host.resolved.config),
        registry_uri.as_deref(),
        &worker_grants,
    )
    .into_iter()
    .filter(|(class, _)| *class != OutboundClass::Mcp)
    {
        let refused = judge.vet(class, &endpoint).err();
        if let Some(refusal) = refused {
            findings.push(endpoint_finding(class, &endpoint, refusal));
        }
        endpoints.push(EndpointRow {
            class,
            endpoint: shown(&endpoint),
            refused: refused.map(OutboundRefusal::code),
        });
    }
    // D-35.8-01 B: boot does not register an undeclared Ollama default and writes a row; the
    // report names it with boot's code and its own rule. It is a failure only when something on
    // this Host uses Ollama (operator ruling R9): otherwise boot merely logs it.
    let mut ollama_reported = false;
    if settings.get("MAOS_OLLAMA_URL").is_none()
        && !crate::outbound_io::ollama_default_declared(host.declarations)
    {
        let used = ollama_use(host, &settings, &members);
        ollama_reported = true;
        findings.push(Finding {
            section: "endpoints",
            subject: format!("provider {}", crate::outbound_io::OLLAMA_DEFAULT),
            code: OLLAMA_UNDECLARED,
            severity: if used.is_some() {
                Severity::Failure
            } else {
                Severity::Warning
            },
            fix: format!(
                "provider={}: add this element to outbound_private ({}) to register the Ollama \
                 provider, or set MAOS_OLLAMA_URL=skip to switch it off; {}",
                crate::outbound_io::OLLAMA_DEFAULT,
                crate::outbound_io::DECLARATIONS_ENV,
                match used {
                    Some(why) => format!("this Host uses Ollama ({why}), so it needs the provider"),
                    None => "nothing on this Host uses Ollama, so serve only logs that the \
                             provider is not registered"
                        .to_owned(),
                }
            ),
        });
    }

    // Live inference with no provider at all is a refusal of its own when Ollama is not the way out.
    if host.live_unavailable && !ollama_reported {
        findings.push(Finding {
            section: "host_config",
            subject: "MAOS_INFERENCE_MODE".to_owned(),
            code: LIVE_PROVIDER_UNAVAILABLE,
            severity: Severity::Failure,
            fix: "MAOS_INFERENCE_MODE=live requires an explicitly configured inference provider: \
                  serve refuses to start without one; export a provider key, point \
                  MAOS_OLLAMA_URL at an Ollama endpoint (and declare it), or choose another \
                  inference_mode"
                .to_owned(),
        });
    }

    // The checks boot runs over the Host file's faces and the operator's registry.
    #[cfg(feature = "online-adapters")]
    if let Err(error) = crate::tls_listener::claim_face_audiences(
        &host.resolved.config,
        crate::enterprise_identity::SsoEnv::from_process().audience,
    ) {
        findings.push(Finding {
            section: "host_config",
            subject: "[host.remote_door] and [host.a2a]".to_owned(),
            code: error.kind.as_str(),
            severity: Severity::Failure,
            fix: format!(
                "{}: serve refuses to start (exit 78); give the operator door (sso_audience) and \
                 the A2A listener ([host.a2a] audience) different audiences",
                error.detail
            ),
        });
    }
    if let Some(reason) = host.secrets_unread {
        // Boot refuses an encrypted-file backend with no KMS configured (exit 78).
        let kms_set = ["MAOS_KMS_MASTER_KEY", "MAOS_KMS_ENDPOINT"]
            .iter()
            .any(|name| settings.get(name).is_some_and(|v| !v.trim().is_empty()));
        if !kms_set {
            findings.push(Finding {
                section: "sources",
                subject: "MAOS_SECRETS_BACKEND".to_owned(),
                code: SECRETS_KMS_MISSING,
                severity: Severity::Failure,
                fix:
                    "MAOS_SECRETS_BACKEND=encrypted-file requires a healthy configured KMS: serve \
                      refuses to start (exit 78) without one; set MAOS_KMS_MASTER_KEY or \
                      MAOS_KMS_ENDPOINT (and declare a private endpoint in outbound_private)"
                        .to_owned(),
            });
        }
        // A verdict that depends on credentials cannot be given: never a clean report.
        findings.push(Finding {
            section: "sources",
            subject: "MAOS_SECRETS_BACKEND".to_owned(),
            code: SECRETS_UNREAD,
            severity: Severity::Failure,
            fix: format!(
                "{reason}; to judge them, run the report with MAOS_SECRETS_BACKEND=env and the \
                 provider keys exported, or confirm the provider registration lines of a booted \
                 Host"
            ),
        });
    }
    if let Some(finding) = registry_finding(host, registry_config.as_ref()) {
        findings.push(finding);
    }

    // Members.
    for member in &members {
        member_findings(
            member,
            host_file,
            settings.get("MAOS_OLLAMA_URL"),
            &mut findings,
        );
    }

    // Subjects the Host starts, and the Workers' price rows.
    let mut subjects = Vec::new();
    for member in &members {
        if let Some(facts) = &member.facts {
            subjects.push(SubjectRow {
                subject: facts.spirit_id.clone(),
                source: match member.source {
                    Source::Manifest => "manifest",
                    _ => "installed",
                },
                standing: host.budget.standing(&facts.spirit_id),
            });
        }
    }
    let mut worker_rows = Vec::new();
    for worker in &workers {
        worker_subject(
            host,
            worker,
            &allowlist,
            grants_text.as_deref(),
            &mut subjects,
            &mut worker_rows,
            &mut findings,
        );
    }
    for row in &subjects {
        match row.standing {
            Standing::Budgeted => {}
            Standing::Unbudgeted => findings.push(Finding {
                section: "subjects",
                subject: row.subject.clone(),
                code: WARNING_UNBUDGETED,
                severity: Severity::Warning,
                fix: unbudgeted_fix(&row.subject, false),
            }),
            Standing::Refused => findings.push(Finding {
                section: "subjects",
                subject: row.subject.clone(),
                code: CODE_ABSENT,
                severity: Severity::Failure,
                fix: unbudgeted_fix(&row.subject, true),
            }),
        }
    }

    UpgradeReport {
        host_file: host_file.to_owned(),
        members,
        endpoints,
        workers: worker_rows,
        subjects,
        findings,
    }
}

fn read_toml(path: &Path) -> Result<toml::Value, &'static str> {
    let text = std::fs::read_to_string(path).map_err(|_| "cannot be read")?;
    toml::from_str(&text).map_err(|_| "does not parse")
}

#[cfg(feature = "online-adapters")]
fn a2a_allow_private(host: &HostRun<'_>) -> bool {
    host.resolved
        .config
        .a2a()
        .is_some_and(crate::host_a2a::A2aHostConfig::outbound_allow_private)
}

#[cfg(not(feature = "online-adapters"))]
fn a2a_allow_private(_: &HostRun<'_>) -> bool {
    false
}

fn endpoint_finding(class: OutboundClass, endpoint: &str, refusal: OutboundRefusal) -> Finding {
    let shown = shown(endpoint);
    let fix = match refusal {
        OutboundRefusal::Http | OutboundRefusal::Loopback | OutboundRefusal::Private => {
            match declaration_for(class, endpoint) {
                Some(element) => format!(
                    "{element}: add this element to outbound_private ({}) to admit exactly this \
                     endpoint",
                    crate::outbound_io::DECLARATIONS_ENV
                ),
                None => format!(
                    "{shown} cannot be declared (plain http is admitted only to a literal \
                     loopback address, never to a host name or another private address): use \
                     https, or for a local endpoint the literal loopback address \
                     (http://127.0.0.1:<port>), then declare that"
                ),
            }
        }
        OutboundRefusal::LinkLocal | OutboundRefusal::Reserved => format!(
            "{shown} answers a link-local or reserved address, which no declaration admits: \
             point the {class} endpoint at a different endpoint"
        ),
        OutboundRefusal::Unresolved => format!(
            "the name of {shown} does not resolve from this host: fix name resolution or point \
             the {class} endpoint at another endpoint (boot resolves it again)"
        ),
        OutboundRefusal::UrlInvalid
            if endpoint == crate::outbound_io::UNPARSABLE_ENDPOINT
                && matches!(class, OutboundClass::Siem | OutboundClass::Postgres) =>
        {
            let setting = if class == OutboundClass::Siem {
                "MAOS_SIEM_ENDPOINT (host[:port], an IPv6 literal in brackets)"
            } else {
                "MAOS_LOOM_POSTGRES (a connection string with a host and a database)"
            };
            format!(
                "{setting} is set but boot cannot read it as an endpoint: correct it, or unset it \
                 (its value is not shown)"
            )
        }
        OutboundRefusal::UrlInvalid | OutboundRefusal::Redirect | OutboundRefusal::Unbound => {
            format!("{shown} is not a usable {class} endpoint: correct the setting that names it")
        }
    };
    Finding {
        section: "endpoints",
        subject: format!("{class} {shown}"),
        code: refusal.code(),
        severity: Severity::Failure,
        fix,
    }
}

/// A refusal boot gives an MCP server's configuration: the static server's flag or URI fails the
/// boot; an OAuth refusal leaves only that server unconfigured (`mcp_live`).
fn mcp_server_finding(refusal: &crate::mcp_oauth::PolicyRefusal, stem: &str) -> Finding {
    use crate::mcp_oauth::STATIC_ALLOW_PRIVATE_INVALID;
    let (severity, fix) = if refusal.code == STATIC_ALLOW_PRIVATE_INVALID {
        (
            Severity::Failure,
            format!(
                "{setting} must be 1, true, 0 or false: serve refuses to start ({code}) with any \
                 other value; correct it or unset it",
                setting = refusal.setting,
                code = refusal.code
            ),
        )
    } else {
        (
            Severity::Warning,
            format!(
                "{setting}: boot leaves the {stem} MCP server unconfigured for the run ({code}); \
                 correct the server's MAOS_MCP_{stem}_OAUTH_* settings, or unset them",
                setting = refusal.setting,
                code = refusal.code
            ),
        )
    };
    Finding {
        section: "endpoints",
        subject: format!("{} (MCP server {stem})", refusal.setting),
        code: refusal.code,
        severity,
        fix,
    }
}

/// Why something on this Host uses the Ollama provider, when something does: a cast member names
/// it, `MAOS_DEFAULT_PROVIDER` selects it, or live inference has no other provider to answer.
fn ollama_use(
    host: &HostRun<'_>,
    settings: &crate::effective_settings::EffectiveSettings,
    members: &[MemberReport],
) -> Option<&'static str> {
    if members.iter().any(|member| {
        member.facts.as_ref().is_some_and(|facts| {
            facts
                .provider_pins
                .iter()
                .any(|(provider, _)| provider == "ollama")
        })
    }) {
        return Some("a cast member names the ollama provider");
    }
    if settings.get("MAOS_DEFAULT_PROVIDER").map(str::trim) == Some("ollama") {
        return Some("MAOS_DEFAULT_PROVIDER selects it");
    }
    // Keys behind an unread backend may register another provider: the report cannot say none does.
    let live = settings.get("MAOS_INFERENCE_MODE").map(str::trim) == Some("live");
    let other_provider = host.secrets_unread.is_some()
        || host.deps.providers.is_some_and(|catalog| {
            catalog
                .iter()
                .any(|(id, provider)| id.as_str() != "ollama" && provider.registered)
        });
    ((live && !other_provider) || host.live_unavailable)
        .then_some("live inference mode has no other provider")
}

/// The refusal of the Host's registry adapter, built the way boot builds it
/// (`outbound_io::registry_port`: URI, development opt-in, key binding, CA), for the registry
/// boot reaches over http(s).
fn registry_finding(
    host: &HostRun<'_>,
    config: Option<&maos_registry::client::RegistryClientConfig>,
) -> Option<Finding> {
    let config = config?;
    let uri = config.uri.as_str();
    if uri.is_empty() || uri == "stub" || uri.starts_with("file://") {
        return None;
    }
    let error = crate::outbound_io::registry_port(
        host.declarations,
        uri,
        &config.security,
        maos_registry::http::RegistryResolver,
    )
    .err()?;
    let fix = if uri.starts_with("http://") && !config.security.development_http {
        "add `development_http = true` to the [registry] table of operator.toml \
         (~/.config/maos/operator.toml): plain http is admitted only to a literal loopback address \
         with that opt-in, even when the endpoint is declared in outbound_private, or use an \
         https registry URI"
            .to_owned()
    } else {
        format!(
            "correct the registry URI, signing key or CA in operator.toml [registry] \
             (MAOS_REGISTRY_URI): serve refuses to start with it ({error})"
        )
    };
    Some(Finding {
        section: "endpoints",
        subject: format!("registry {}", shown(uri)),
        code: REGISTRY_REFUSED,
        severity: Severity::Failure,
        fix,
    })
}

fn unbudgeted_fix(subject: &str, refuse: bool) -> String {
    if subject == SCHEMA1_WORKER_SUBJECT {
        // The gate never consults the policy for a schema-1 Worker (it has no identity), so an
        // entry cannot clear this finding; only a schema-2 identity or the switch can.
        let consequence = if refuse {
            "under budget_refusal = \"refuse\" it is refused at start (budget_absent)"
        } else {
            "it starts with a warning row (the release after v1.2.0 refuses by default)"
        };
        return format!(
            "a schema-1 Worker has no identity, so no budgets entry can name it and the budget \
             policy is never read for it; {consequence}: move its manifest to \
             manifest_schema_version = 2 with a class_name and class_version, then add a budgets \
             entry for that class_name to the budget policy file (budget_policy_file, \
             MAOS_BUDGET_POLICY_FILE){}",
            if refuse {
                " (or set budget_refusal = \"warn\", MAOS_BUDGET_REFUSAL, to let it start unbudgeted)"
            } else {
                ""
            }
        );
    }
    let consequence = if refuse {
        "under budget_refusal = \"refuse\" it is refused at start"
    } else {
        "it starts with a warning row (the release after v1.2.0 refuses by default)"
    };
    format!(
        "add a budgets entry for \"{subject}\" to the budget policy file (budget_policy_file, \
         MAOS_BUDGET_POLICY_FILE); without one {consequence}"
    )
}

fn member_findings(
    member: &MemberReport,
    host_file: &Path,
    ollama_url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let disposition = &member.disposition;
    if disposition.outcome == Outcome::Held {
        out.push(Finding {
            section: "members",
            subject: member.name.clone(),
            code: CODE_HELD,
            severity: Severity::Held,
            fix: "the member is under an active quarantine hold and starts held: release the \
                  hold (maosctl quarantine-release) if it should run"
                .into(),
        });
    }
    for failure in &disposition.failures {
        // The budget gate's verdict is reported once, in the subjects section.
        if failure.gate == Gate::BudgetStanding {
            continue;
        }
        out.push(Finding {
            section: "members",
            subject: member.name.clone(),
            code: failure.code,
            severity: Severity::Failure,
            fix: member_fix(member, failure, host_file, ollama_url),
        });
    }
    for warning in &disposition.warnings {
        if *warning == WARNING_UNBUDGETED {
            continue;
        }
        out.push(Finding {
            section: "members",
            subject: member.name.clone(),
            code: warning,
            severity: Severity::Warning,
            fix: "the registry recorded a yank warning for this version: move to a newer \
                  version of the package"
                .into(),
        });
    }
}

fn member_fix(
    member: &MemberReport,
    failure: &GateFailure,
    host_file: &Path,
    ollama_url: Option<&str>,
) -> String {
    match &failure.refusal {
        Some(AdmissionRefusal::InstalledPublisherUnanchored { .. }) => pin_entry_fix(member)
            .unwrap_or_else(|| {
                "add an entry for this Spirit to the publisher pins file (publisher_pins_file)"
                    .into()
            }),
        Some(AdmissionRefusal::EndpointPinMismatch { provider }) => {
            old_default_pin_fix(member, provider, ollama_url).unwrap_or_else(|| {
                format!(
                    "the provider_endpoint_pin of provider '{provider}' does not match the \
                     endpoint this Host configures: pin the SHA-256 of that endpoint"
                )
            })
        }
        _ if member.source == Source::Manifest => format!(
            "the {} gate refused this manifest member: correct the manifest file or the Host \
             file, then run `maos preflight --config {} --upgrade` again (a manifest member is \
             judged only by the upgrade report)",
            failure.gate.as_str(),
            host_file.display()
        ),
        _ => format!(
            "the {} gate refused this member: run `maos preflight --config {} --installed {}` \
             for its list and correct the package or the Host file",
            failure.gate.as_str(),
            host_file.display(),
            member.name
        ),
    }
}

/// The `publisher_pins_file` entry for the package on disk (what `maosctl spirit install` prints).
fn pin_entry_fix(member: &MemberReport) -> Option<String> {
    let publisher = member.facts.as_ref()?.publisher?;
    let entry = serde_json::json!({
        "kind": "spirit",
        "name": member.name,
        "keys": [{"algorithm": "ed25519", "public_key": hex::encode(publisher)}],
    });
    Some(format!(
        "add {entry} to the pins array of the publisher pins file (publisher_pins_file); the key \
         is derived from the installed package: confirm it with the publisher before adding it"
    ))
}

/// When the pin is the one computed over the pre-v1.2.0 Ollama default, the pin over the endpoint
/// the Host registers now: an explicit `MAOS_OLLAMA_URL` (hashed as written, as admission hashes
/// it), else the current default.
fn old_default_pin_fix(
    member: &MemberReport,
    provider: &str,
    ollama_url: Option<&str>,
) -> Option<String> {
    use sha2::Digest as _;
    let digest = |text: &str| hex::encode(sha2::Sha256::digest(text.as_bytes()));
    let old = digest(OLD_OLLAMA_DEFAULT);
    let facts = member.facts.as_ref()?;
    let stale = facts.provider_pins.iter().any(|(id, pin)| {
        id == provider
            && pin
                .as_deref()
                .is_some_and(|pin| pin.eq_ignore_ascii_case(&old))
    });
    stale.then(|| match ollama_url {
        Some(url) if !url.trim().is_empty() && url != "skip" => format!(
            "set provider_endpoint_pin of provider '{provider}' to {}: the SHA-256 of the exact \
             value of MAOS_OLLAMA_URL (the pin over {OLD_OLLAMA_DEFAULT} no longer matches the \
             endpoint this Host registers; the value is not shown)",
            digest(url)
        ),
        _ => format!(
            "set provider_endpoint_pin of provider '{provider}' to {}: the SHA-256 of {} (the \
             pin over {OLD_OLLAMA_DEFAULT} no longer matches, since the default is the literal \
             loopback address)",
            digest(crate::outbound_io::OLLAMA_DEFAULT),
            crate::outbound_io::OLLAMA_DEFAULT
        ),
    })
}

/// One Worker manifest: its budget subject, and for a budgeted one its price rows.
#[cfg_attr(not(unix), allow(unused_variables))]
fn worker_subject(
    host: &HostRun<'_>,
    worker: &WorkerManifest,
    allowlist: &maos_domain::host_grant::StaticHostGrantAllowlist,
    grants_text: Option<&str>,
    subjects: &mut Vec<SubjectRow>,
    rows: &mut Vec<WorkerRow>,
    findings: &mut Vec<Finding>,
) {
    let unusable = |why: String| Finding {
        section: "workers",
        subject: worker.label.clone(),
        code: WORKER_UNUSABLE,
        severity: Severity::Failure,
        fix: format!("{why}: correct the Worker manifest the Host file names"),
    };
    let identity = match crate::worker_spawn::take_worker_section(&worker.root) {
        Ok((_, identity)) => identity,
        // A fixed reason: the parser's own text can quote a value of the manifest.
        Err(_) => {
            findings.push(unusable(
                "its [cli_wrapper] section or schema version is refused".into(),
            ));
            return;
        }
    };
    let (subject, standing) = match &identity {
        Some((name, _)) => (name.clone(), host.budget.standing(name)),
        // A schema-1 Worker has no identity: the policy is never consulted for it.
        None => (
            SCHEMA1_WORKER_SUBJECT.to_owned(),
            host.budget.without_entry(),
        ),
    };
    subjects.push(SubjectRow {
        subject: subject.clone(),
        source: worker.source,
        standing,
    });
    let budgeted = identity.is_some() && standing == Standing::Budgeted;
    let mut row = WorkerRow {
        subject: subject.clone(),
        manifest: worker.label.clone(),
        budgeted,
        bindings: Vec::new(),
    };
    // Every named Worker is validated as launch validates it (strict parse, command resolution),
    // budgeted or not; only the binding and price-row checks need a budget entry.
    #[cfg(unix)]
    match crate::worker_spawn::worker_view(&worker.root, allowlist, grants_text) {
        Ok(view) if budgeted => price_rows(host, &subject, &view, &mut row, findings),
        Ok(_) => {}
        Err(why) => findings.push(unusable(format!("launch refuses it: {why}"))),
    }
    rows.push(row);
}

/// A budgeted Worker's reachable providers: a missing binding, an unpriced model and an
/// uncapped price row, each as boot's calls would meet them (D-35.8-08 A).
#[cfg(unix)]
fn price_rows(
    host: &HostRun<'_>,
    subject: &str,
    view: &crate::worker_spawn::WorkerView,
    row: &mut WorkerRow,
    findings: &mut Vec<Finding>,
) {
    let Some(policy) = host.budget.policy() else {
        return;
    };
    for provider in crate::worker_spawn::unbound_providers(
        Some(subject),
        &view.requested,
        &view.granted,
        &view.models,
    ) {
        row.bindings.push(BindingRow {
            provider,
            model: None,
            priced: false,
            output_cap: false,
        });
        findings.push(Finding {
            section: "workers",
            subject: subject.to_owned(),
            code: MODEL_UNBOUND,
            severity: Severity::Warning,
            fix: format!(
                "every {provider} call of this Worker will be refused: bind a model in the \
                 [grant.egress_models] table of its grant in the host grants file \
                 (MAOS_HOST_GRANTS), as {provider} = \"<model>\""
            ),
        });
    }
    let reachable = crate::egress_usage::default_providers();
    for (kind, model) in &view.models {
        let reached = reachable.iter().any(|(destination, provider)| {
            provider == kind
                && view.requested.contains(destination)
                && view.granted.contains(destination)
        });
        if !reached {
            continue;
        }
        let provider = kind.name();
        let price = policy.price(provider, model);
        row.bindings.push(BindingRow {
            provider,
            model: Some(model.clone()),
            priced: price.is_some(),
            output_cap: price.is_some_and(|price| price.max_output_tokens.is_some()),
        });
        match price {
            None => findings.push(Finding {
                section: "workers",
                subject: subject.to_owned(),
                code: UNPRICED,
                severity: Severity::Warning,
                fix: format!(
                    "{provider} model {model} has no price row, so every call of this Worker to \
                     it will be refused: add a prices row for provider {provider}, model {model} \
                     to the budget policy file"
                ),
            }),
            Some(price) if price.max_output_tokens.is_none() => findings.push(Finding {
                section: "workers",
                subject: subject.to_owned(),
                code: OUTPUT_CAP_UNBOUNDED,
                severity: Severity::Warning,
                fix: format!(
                    "{provider} model {model} (the price row of provider {provider}, model \
                     {model}) has no max_output_tokens: add that field to the row, or a call \
                     that sets no output cap of its own is refused as unbounded"
                ),
            }),
            Some(_) => {}
        }
    }
}
