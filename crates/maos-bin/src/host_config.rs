#![forbid(unsafe_code)]

//! Story 22-1 — the Host configuration file and the standing cast.
//!
//! `maos serve --config <host.toml>` starts a Host from ONE file. The file declares the
//! Host's settings (one documented key per setting, each mapped to one registered
//! `MAOS_*` name by [`HOST_SETTINGS`]) and the standing cast (`[[host.spirits]]`).
//! The cast is fed through the existing topology and installed boot paths: there is no
//! restore mechanism, so a restart brings the same Spirits back because the file names
//! them (D-22-1-03 A).
//!
//! ```toml
//! [host]
//! home = "/srv/maos"                  # MAOS_HOME
//! door_bind = "127.0.0.1:7600"        # MAOS_OPERATOR_HTTP_BIND
//! region = "eu-west"                  # MAOS_REGION_HOME
//! crypto_provider = "ring"            # MAOS_CRYPTO_PROVIDER
//! inference_mode = "replay"           # MAOS_INFERENCE_MODE
//! audit_rotate_bytes = 268435456       # MAOS_AUDIT_ROTATE_BYTES (default 256 MiB)
//! audit_rotate_days = 30               # MAOS_AUDIT_ROTATE_DAYS (default 30)
//! audit_keep_days = 365                # MAOS_AUDIT_KEEP_DAYS (default unset keeps every segment; at least 184)
//! audit_accept_algorithms = ["Ed25519"] # MAOS_AUDIT_ACCEPT_ALGORITHMS (list; default Ed25519)
//! audit_required_signatures = 1        # MAOS_AUDIT_REQUIRED_SIGNATURES (default 1; 1 to 16)
//! audit_scrub_truncate_wait_secs = 30  # MAOS_AUDIT_SCRUB_TRUNCATE_WAIT_SECS (default 30; 1 to 3600)
//! audit_checkpoint_interval_secs = 60  # MAOS_AUDIT_CHECKPOINT_INTERVAL_SECS (default 60; 10 to 86400, or "none")
//! audit_witnesses = ["w.example/w1 w.example/w1+<id>+<key> https://w.example/log"]  # MAOS_AUDIT_WITNESSES (list; absent: no witness)
//! audit_witness_interval_secs = 300    # MAOS_AUDIT_WITNESS_INTERVAL_SECS (default 300; 10 to 86400)
//! audit_witness_timeout_secs = 15      # MAOS_AUDIT_WITNESS_TIMEOUT_SECS (default 15; 1 to 120)
//! audit_witness_export_wait_secs = 20  # MAOS_AUDIT_WITNESS_EXPORT_WAIT_SECS (default 20; 0 to 120, 0: do not wait)
//! budget_policy_file = "/etc/maos/budget.json"   # MAOS_BUDGET_POLICY_FILE (absent: no budgets)
//! budget_refusal = "warn"              # MAOS_BUDGET_REFUSAL: warn (absent; v1.2.0) or refuse
//! publisher_pins_file = "/etc/maos/publisher-pins.json"  # MAOS_PUBLISHER_PINS_FILE (absent: no installed Spirit boots)
//! outbound_private = ["provider=http://127.0.0.1:11434"]  # MAOS_OUTBOUND_PRIVATE (list; <class>=<scheme>://<host>:<port>; absent: none declared)
//! sso_issuers = ["https://idp.example"]          # MAOS_SSO_ISSUERS (list; joined with ",")
//! sso_audience = "maos-door"                     # MAOS_SSO_AUDIENCE
//! sso_jwks_file = "jwks.json"                    # JSON placed in MAOS_SSO_JWKS (64 KiB bound)
//!
//! [[host.spirits]]
//! manifest = "spirits/butler/manifest.toml"   # a topology entry; `path` is an alias
//!
//! [[host.spirits]]
//! installed = "researcher"            # a registry-installed Spirit
//!
//! [[host.a2a_peers]]                  # ADR-012 consent between cast members (Story 22-8)
//! spirit = "mira"
//! send_allowlist = ["diagnosis-handoff:read-only-evidence"]
//!
//! [[host.a2a_peers]]
//! spirit = "nash"
//! accept_allowlist = ["diagnosis-handoff:read-only-evidence"]
//! ```
//!
//! A refusal is typed ([`HostConfigKind`]) and never a warning. The environment overrides a
//! key for the process and never stands in for a missing or invalid file.

use crate::topology::TopologyEntry;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const ENV_HOME: &str = "MAOS_HOME";
const ENV_DOOR_BIND: &str = "MAOS_OPERATOR_HTTP_BIND";
const ENV_REGION: &str = "MAOS_REGION_HOME";
const ENV_CRYPTO: &str = "MAOS_CRYPTO_PROVIDER";
const ENV_INFERENCE: &str = "MAOS_INFERENCE_MODE";
const ENV_BUDGET_POLICY_FILE: &str = crate::budget_policy::POLICY_FILE_ENV;
const ENV_BUDGET_REFUSAL: &str = crate::budget_gate::REFUSAL_ENV;
const ENV_PUBLISHER_PINS_FILE: &str = crate::publisher_trust::FILE_ENV;
const ENV_OUTBOUND_PRIVATE: &str = crate::outbound_io::DECLARATIONS_ENV;
const ENV_FOREIGN_AGENTS: &str = crate::foreign::config::AGENTS_ENV;
const ENV_FOREIGN_APPROVAL_HOLD: &str = crate::foreign::config::APPROVAL_HOLD_ENV;
const ENV_FOREIGN_OPERATION_ID_HEADER: &str = crate::foreign::config::OPERATION_ID_HEADER_ENV;
const ENV_FOREIGN_ACP_PERMISSION: &str = crate::foreign::config::ACP_PERMISSION_ENV;
const ENV_SSO_ISSUERS: &str = "MAOS_SSO_ISSUERS";
const ENV_SSO_AUDIENCE: &str = "MAOS_SSO_AUDIENCE";
const ENV_SSO_JWKS: &str = "MAOS_SSO_JWKS";
const ENV_SSO_DISCOVERY_ISSUER: &str = "MAOS_SSO_DISCOVERY_ISSUER";
const ENV_SSO_ALGS: &str = "MAOS_SSO_ALGS";
const ENV_SSO_JWKS_TTL: &str = "MAOS_SSO_JWKS_TTL_SECS";
const ENV_SSO_JWKS_MIN_REFRESH: &str = "MAOS_SSO_JWKS_MIN_REFRESH_SECS";

/// What an absent setting means (E35 AD-17). `Closed`: a security setting whose absence leaves the
/// guarded capability off or refusing. `Default`: an operational setting with a documented default that
/// opens no control. `Warn`: allowed only for `budget_refusal` (the SQ-4 exception).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Absent {
    Closed,
    Default(&'static str),
    Warn,
}

/// Every Host-level setting: its `[host]` key, its registered environment name and its absent class.
/// The Host file accepts no other setting key (`deny_unknown_fields`). List keys take a TOML array;
/// an element containing `,` is refused, then the array is joined with `,` into the environment name.
pub const HOST_SETTINGS: &[(&str, &str, Absent)] = &[
    (
        "home",
        ENV_HOME,
        Absent::Default("the data-root precedence"),
    ),
    ("door_bind", ENV_DOOR_BIND, Absent::Closed),
    (
        "region",
        ENV_REGION,
        Absent::Default("unset: no region pinning"),
    ),
    ("crypto_provider", ENV_CRYPTO, Absent::Default("ring")),
    (
        "inference_mode",
        ENV_INFERENCE,
        Absent::Default("deterministic unless a cassette selects replay or --live selects live"),
    ),
    (
        "audit_rotate_bytes",
        maos_cli::audit_rotation::ENV_ROTATE_BYTES,
        Absent::Default("268435456"),
    ),
    (
        "audit_rotate_days",
        maos_cli::audit_rotation::ENV_ROTATE_DAYS,
        Absent::Default("30"),
    ),
    (
        "audit_keep_days",
        maos_cli::audit_rotation::ENV_KEEP_DAYS,
        Absent::Closed,
    ),
    // E36 (OD-6 A): absent, a head is accepted with Ed25519 and one valid signature.
    (
        "audit_accept_algorithms",
        maos_audit::signature::ENV_ACCEPT_ALGORITHMS,
        Absent::Default("Ed25519"),
    ),
    (
        "audit_required_signatures",
        maos_audit::signature::ENV_REQUIRED_SIGNATURES,
        Absent::Default("1"),
    ),
    // E36 story 36.2-B: how long scrub completion waits for the WAL truncate; absent means 30 s.
    (
        "audit_scrub_truncate_wait_secs",
        maos_iac::adapter::transparency_log::ENV_SCRUB_TRUNCATE_WAIT_SECS,
        Absent::Default("30"),
    ),
    // E36 story 36.2-D: how often the Host signs a head; absent means 60 s, `none` runs no cycle.
    (
        "audit_checkpoint_interval_secs",
        maos_iac::adapter::transparency_log::ENV_CHECKPOINT_INTERVAL_SECS,
        Absent::Default("60"),
    ),
    // E37 story 37.4: absent, no witness, no worker and no network.
    (
        "audit_witnesses",
        crate::witness_host::ENV_WITNESSES,
        Absent::Closed,
    ),
    (
        "audit_witness_interval_secs",
        crate::witness_host::ENV_WITNESS_INTERVAL_SECS,
        Absent::Default("300"),
    ),
    (
        "audit_witness_timeout_secs",
        crate::witness_host::ENV_WITNESS_TIMEOUT_SECS,
        Absent::Default("15"),
    ),
    (
        "audit_witness_export_wait_secs",
        crate::witness_host::ENV_WITNESS_EXPORT_WAIT_SECS,
        Absent::Default("20"),
    ),
    ("budget_policy_file", ENV_BUDGET_POLICY_FILE, Absent::Closed),
    // The one `warn` (E35 SQ-4): in v1.2.0 an absent switch lets an unbudgeted Spirit start with a
    // logged warning; the release after v1.2.0 makes it `closed` and re-pins the unit test.
    ("budget_refusal", ENV_BUDGET_REFUSAL, Absent::Warn),
    // E35 AD-22: absent, no installed Spirit is anchored, so every one is refused at boot.
    (
        "publisher_pins_file",
        ENV_PUBLISHER_PINS_FILE,
        Absent::Closed,
    ),
    // E35 AD-18: absent, no endpoint is declared, so every outbound class admits public https only.
    ("outbound_private", ENV_OUTBOUND_PRIVATE, Absent::Closed),
    // E38: absent, the `container` form and the ACP Worker are refused admission.
    ("foreign_agents", ENV_FOREIGN_AGENTS, Absent::Closed),
    // E38 38.4: the longest a foreign request is held for an approval or a halt.
    (
        "foreign_approval_hold_ms",
        ENV_FOREIGN_APPROVAL_HOLD,
        Absent::Default("30000"),
    ),
    // E38 38.6: how a foreign agent's permission requests are answered.
    (
        "foreign_acp_permission",
        ENV_FOREIGN_ACP_PERMISSION,
        Absent::Default("reject"),
    ),
    // E38 38.3: absent, no destination is told the Host's operation id.
    (
        "foreign_operation_id_header",
        ENV_FOREIGN_OPERATION_ID_HEADER,
        Absent::Closed,
    ),
    ("sso_issuers", ENV_SSO_ISSUERS, Absent::Closed),
    ("sso_audience", ENV_SSO_AUDIENCE, Absent::Closed),
    ("sso_jwks_file", ENV_SSO_JWKS, Absent::Closed),
    (
        "sso_discovery_issuer",
        ENV_SSO_DISCOVERY_ISSUER,
        Absent::Closed,
    ),
    ("sso_algs", ENV_SSO_ALGS, Absent::Default("RS256,ES256")),
    (
        "sso_jwks_ttl_secs",
        ENV_SSO_JWKS_TTL,
        Absent::Default("3600"),
    ),
    (
        "sso_jwks_min_refresh_secs",
        ENV_SSO_JWKS_MIN_REFRESH,
        Absent::Default("30"),
    ),
];

/// The most a `sso_jwks_file` may hold.
const MAX_JWKS_BYTES: u64 = 64 * 1024;

/// The stable error kind of a typed boot refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostConfigKind {
    Missing,
    Parse,
    CastEntry,
    CastHostKey,
    Setting,
    OlderFile,
    InstalledMissing,
    InstalledRefused,
    A2aPeer,
    A2a,
    A2aUnsupportedBuild,
    Mcp,
    Tasks,
    Foreign,
    RemoteDoor,
    RemoteDoorSso,
    RemoteDoorUnsupportedBuild,
}

impl HostConfigKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "host_config_missing",
            Self::Parse => "host_config_parse",
            Self::CastEntry => "host_config_cast_entry",
            Self::CastHostKey => "host_config_cast_host_key",
            Self::Setting => "host_config_setting",
            Self::OlderFile => "host_config_older_file_disagrees",
            Self::InstalledMissing => "host_config_installed_missing",
            Self::InstalledRefused => "host_config_installed_refused",
            Self::A2aPeer => "host_config_a2a_peer",
            Self::A2a => "host_config_a2a",
            Self::A2aUnsupportedBuild => "a2a_unsupported_build",
            Self::Mcp => "host_config_mcp",
            Self::Tasks => "host_config_tasks",
            Self::Foreign => "host_config_foreign",
            // maos-control: remote_operator_door
            Self::RemoteDoor => "host_config_remote_door",
            // maos-control: remote_operator_door
            Self::RemoteDoorSso => "host_config_remote_door_sso",
            // maos-control: remote_operator_door
            Self::RemoteDoorUnsupportedBuild => "remote_door_unsupported_build",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfigError {
    pub kind: HostConfigKind,
    pub detail: String,
}

impl std::fmt::Display for HostConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind.as_str(), self.detail)
    }
}

impl std::error::Error for HostConfigError {}

pub(crate) fn refuse(kind: HostConfigKind, detail: impl Into<String>) -> HostConfigError {
    HostConfigError {
        kind,
        detail: detail.into(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostFile {
    host: HostSection,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostSection {
    home: Option<String>,
    door_bind: Option<String>,
    region: Option<String>,
    crypto_provider: Option<String>,
    inference_mode: Option<String>,
    audit_rotate_bytes: Option<SettingValue>,
    audit_rotate_days: Option<SettingValue>,
    audit_keep_days: Option<SettingValue>,
    audit_accept_algorithms: Option<SettingValue>,
    audit_required_signatures: Option<SettingValue>,
    audit_scrub_truncate_wait_secs: Option<SettingValue>,
    audit_checkpoint_interval_secs: Option<SettingValue>,
    audit_witnesses: Option<SettingValue>,
    audit_witness_interval_secs: Option<SettingValue>,
    audit_witness_timeout_secs: Option<SettingValue>,
    audit_witness_export_wait_secs: Option<SettingValue>,
    budget_policy_file: Option<String>,
    budget_refusal: Option<String>,
    publisher_pins_file: Option<String>,
    outbound_private: Option<SettingValue>,
    foreign_agents: Option<bool>,
    foreign_approval_hold_ms: Option<SettingValue>,
    foreign_acp_permission: Option<String>,
    foreign_operation_id_header: Option<bool>,
    /// Story 38.2 — `[host.foreign_fs_roots]` and `[host.foreign_tools]`, the operator's grants to foreign agents
    /// ([`crate::foreign::config::ForeignGrants`]). Tables carry no `MAOS_*` name. Absent: nothing granted.
    #[serde(default)]
    foreign_fs_roots: Option<toml::Value>,
    #[serde(default)]
    foreign_tools: Option<toml::Value>,
    /// Story 38.5 — `[host.foreign_providers]`: `"host:port" = "openai" | "anthropic"`, the provider endpoints a
    /// foreign run may be sent to with the Host's own key. Absent: no foreign request carries one.
    #[serde(default)]
    foreign_providers: Option<BTreeMap<String, String>>,
    sso_issuers: Option<SettingValue>,
    sso_audience: Option<String>,
    sso_jwks_file: Option<String>,
    sso_discovery_issuer: Option<String>,
    sso_algs: Option<SettingValue>,
    sso_jwks_ttl_secs: Option<SettingValue>,
    sso_jwks_min_refresh_secs: Option<SettingValue>,
    #[serde(default)]
    spirits: Vec<CastEntry>,
    /// Story 22-8 (D-22-8-07 A) — `[[host.a2a_peers]]`: the operator's ADR-012 consent between
    /// cast members, forwarded verbatim to the topology loader's `[[topology.a2a_peers]]`
    /// (which refuses unknown keys). A table, so it carries no `MAOS_*` name (ADR-071 §2).
    #[serde(default)]
    a2a_peers: Vec<toml::Value>,
    /// Story 23-5 (D-23-5-16 A) — `[host.a2a]`, parsed as a value so every shape error is the
    /// typed `host_config_a2a` refusal. Absent: no listener. A table carries no `MAOS_*` name.
    #[serde(default)]
    a2a: Option<toml::Value>,
    /// Story 35.9 (D-35.9-01 A, -06 A) — `[host.remote_door]`, parsed as a value so every shape
    /// error is the typed `host_config_remote_door` refusal. Absent: no off-host door.
    #[serde(default)]
    remote_door: Option<toml::Value>,
    /// Story 43.3 (AD-9) — `[host.tasks]`, parsed as a value so every shape error is the typed
    /// `host_config_tasks` refusal. Absent: the defaults (a 7-day replay window, 30-day retention, 1 GiB).
    #[serde(default)]
    tasks: Option<toml::Value>,
    /// Story 39.5 — `[host.mcp]`, parsed as a value so every shape error is the typed `host_config_mcp` refusal.
    /// Absent: no MCP listener.
    #[serde(default)]
    mcp: Option<toml::Value>,
    /// Story 39.2 — `[host.reach]`: how the outside faces answer. Absent: the defaults.
    #[serde(default)]
    reach: Option<toml::Value>,
}

/// `[host.reach]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReachSection {
    blocking_recheck_ms: Option<u64>,
}

/// The keys of `[[topology.spirits]]` plus `installed`. `host` is parsed only so its
/// presence is a typed refusal: a cross-host target is not a standing-cast member.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CastEntry {
    manifest: Option<String>,
    path: Option<String>,
    host: Option<toml::Value>,
    installed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CastSpirit {
    Manifest(PathBuf),
    Installed(String),
}

#[derive(Debug)]
pub struct HostConfig {
    path: PathBuf,
    section: HostSection,
    /// The keys the file sets, each as its environment name and final text value (lists joined,
    /// the JWKS file read), in `HOST_SETTINGS` order. One conversion, shared by boot and verify.
    settings: Vec<(&'static str, String)>,
    /// The signature policy (`audit_accept_algorithms`, `audit_required_signatures`), resolved
    /// once from the environment over the file. The Host applies it whenever it verifies a head.
    signature_policy: maos_audit::signature::SignaturePolicy,
    cast: Vec<CastSpirit>,
    a2a: Option<crate::host_a2a::A2aHostConfig>,
    foreign: crate::foreign::config::ForeignGrants,
    foreign_providers: Vec<(
        maos_domain::host_grant::EgressDestination,
        crate::provider_kind::ProviderKind,
    )>,
    tasks: crate::host_tasks::TasksSettings,
    #[cfg(feature = "online-adapters")]
    remote_door: Option<crate::host_remote_door::RemoteDoorHostConfig>,
    #[cfg(feature = "online-adapters")]
    mcp: Option<crate::host_mcp::McpHostConfig>,
}

/// Every `HOST_SETTINGS` key, classified: `true` when a value set by a Host file someone else can
/// write can lower a control (it moves the data root with its holds and audit log, opens the door,
/// changes crypto, region, inference or SSO trust, or relaxes the audit or budget policy),
/// `false` for pure tuning (rotation size and age, the scrub wait). A key missing here fails
/// `every_host_setting_is_classified`, so a new key cannot go unreported by default. Tables
/// `host.a2a`, `host.mcp` and `host.remote_door` open a listener and are reported beside them.
const SETTING_CLASS: &[(&str, bool)] = &[
    ("home", true),
    ("door_bind", true),
    ("region", true),
    ("crypto_provider", true),
    ("inference_mode", true),
    ("audit_rotate_bytes", false),
    ("audit_rotate_days", false),
    ("audit_keep_days", true),
    ("audit_accept_algorithms", true),
    ("audit_required_signatures", true),
    ("audit_scrub_truncate_wait_secs", false),
    // A long interval leaves rows unsigned for that long.
    ("audit_checkpoint_interval_secs", true),
    // A witness list sends the head outside; long waits and intervals leave heads unwitnessed.
    ("audit_witnesses", true),
    ("audit_witness_interval_secs", true),
    ("audit_witness_timeout_secs", false),
    ("audit_witness_export_wait_secs", false),
    ("budget_policy_file", true),
    ("budget_refusal", true),
    ("publisher_pins_file", true),
    ("outbound_private", true),
    ("foreign_agents", true),
    // The store's own window bounds it; a longer hold releases nothing by itself.
    ("foreign_approval_hold_ms", false),
    // `allow_once` and `ask` let an agent use tools inside its sandbox.
    ("foreign_acp_permission", true),
    ("foreign_operation_id_header", true),
    ("sso_issuers", true),
    ("sso_audience", true),
    ("sso_jwks_file", true),
    ("sso_discovery_issuer", true),
    ("sso_algs", true),
    ("sso_jwks_ttl_secs", true),
    ("sso_jwks_min_refresh_secs", true),
];

/// A Host file the installer rule would reject that sets keys which can weaken a control
/// ([`HostConfig::exposure`]). Names keys, never values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFileExposure {
    pub why: crate::operator_trust::Unprotection,
    pub keys: Vec<&'static str>,
}

impl HostFileExposure {
    /// The one line boot, `maos verify` and `maos preflight` print.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "host_file_unprotected: the Host file or a directory above it fails the installer rule ({:?}) \
             and sets keys that can weaken a control: {}; whoever can write it can change them, and the environment still wins",
            self.why,
            self.keys.join(", ")
        )
    }
}

/// Story 35.9 (D-35.9-01 A) — every Host TABLE and its absent class. `HOST_SETTINGS` holds scalar
/// keys that map to an environment name; a table maps to none (ADR-071 §2), so its class is
/// declared here. An absent table opens nothing.
pub const HOST_TABLES: &[(&str, Absent)] = &[
    ("host.a2a", Absent::Closed),
    ("host.foreign_fs_roots", Absent::Closed),
    ("host.foreign_providers", Absent::Closed),
    ("host.foreign_tools", Absent::Closed),
    ("host.mcp", Absent::Closed),
    ("host.remote_door", Absent::Closed),
    (
        "host.tasks",
        Absent::Default("a 7-day replay window, 30-day result retention and a 1 GiB store"),
    ),
];

/// `maos serve --config <path>` — the only form.
pub fn parse_serve_args(args: &[String]) -> Result<PathBuf, String> {
    match args {
        [flag, path] if flag == "--config" && !path.starts_with("--") => Ok(PathBuf::from(path)),
        _ => Err("maos serve: expected: serve --config <host.toml>".into()),
    }
}

/// What [`resolve_for_serve`] resolved from one Host file.
#[derive(Debug)]
pub struct ResolvedHost {
    pub config: HostConfig,
    /// The cast's installed members, in cast order, with their installed manifest paths.
    pub installed: Vec<(String, PathBuf)>,
    /// Every installed package of the registry root (boot's `host_knows` reads the same set).
    pub inventory: Vec<(String, PathBuf)>,
}

/// Why [`resolve_for_serve`] refused: the Host file (a typed `host_config_*` refusal) or the
/// registry inventory it selects the cast from.
#[derive(Debug)]
pub enum ResolveError {
    Host(HostConfigError),
    Inventory(String),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Host(error) => error.fmt(f),
            Self::Inventory(why) => write!(f, "cannot read the installed inventory: {why}"),
        }
    }
}

impl std::error::Error for ResolveError {}

impl From<HostConfigError> for ResolveError {
    fn from(error: HostConfigError) -> Self {
        Self::Host(error)
    }
}

/// Read, validate and apply the Host file exactly as `maos serve` does (story 35.7): load it,
/// apply its overlay to this process's environment (a set variable overrides a key; done before
/// any worker task reads the environment), reconcile the older files, and pick the cast's
/// installed members from the registry inventory. `maos serve` and `maos preflight --config` both
/// call this one function, so a Host file is refused with the same code by both. It reads files
/// and writes none.
///
/// # Errors
/// The Host file is refused, or the registry inventory cannot be read.
pub fn resolve_for_serve(path: &Path) -> Result<ResolvedHost, ResolveError> {
    resolve(path, true)
}

/// [`resolve_for_serve`] for `maos preflight --config --upgrade`: it does not refuse an
/// `audit_keep_days` below the floor (file or environment), so the report can list it as a
/// finding with its fix. Every other refusal is boot's, unchanged; the finding itself is made
/// by the same function boot uses ([`audit_keep_days_refusal`]).
///
/// # Errors
/// As [`resolve_for_serve`], except for the `audit_keep_days` floor.
pub fn resolve_for_report(path: &Path) -> Result<ResolvedHost, ResolveError> {
    resolve(path, false)
}

/// Boot's decision on the `audit_keep_days` this process resolves (the Host file's key reaches
/// `MAOS_AUDIT_KEEP_DAYS` through the overlay; a held variable wins): the refusal text, or `None`
/// when it boots (unset, empty, or at least the floor).
#[must_use]
pub fn audit_keep_days_refusal(value: Option<&str>) -> Option<String> {
    let value = value.filter(|v| !v.is_empty())?;
    validate_setting("audit_keep_days", value)
        .err()
        .map(|error| error.to_string())
}

fn resolve(path: &Path, enforce_keep_days: bool) -> Result<ResolvedHost, ResolveError> {
    let config = HostConfig::load_inner(path, &|name| std::env::var(name).ok(), enforce_keep_days)?;
    for (name, value) in config.env_overlay(&|name| std::env::var_os(name).is_some()) {
        std::env::set_var(name, value);
    }
    let operator_toml = std::env::var_os("HOME").and_then(|home| {
        std::fs::read_to_string(PathBuf::from(home).join(".config/maos/operator.toml")).ok()
    });
    let config_toml = match maos_domain::operator_door::maos_home() {
        Ok(Some(home)) => std::fs::read_to_string(home.join("config.toml")).ok(),
        _ => None,
    };
    config.reconcile_older_files(
        &|name| std::env::var(name).ok(),
        operator_toml.as_deref(),
        config_toml.as_deref(),
    )?;
    let inventory = maos_registry::storage::LocalFsRegistryStorage::default_installed_manifests()
        .map_err(|error| ResolveError::Inventory(error.to_string()))?;
    let installed = config.select_installed(inventory.clone())?;
    Ok(ResolvedHost {
        config,
        installed,
        inventory,
    })
}

/// The home region that stamps rows: the ONE value the composition root passes to
/// `.with_home_region`, and the value the cohort boot reconciles against the signed manifest.
/// Under `serve` the Host file's `region` key reaches the reader as `MAOS_REGION_HOME`.
pub fn stamped_home_region() -> Option<maos_domain::region::Region> {
    maos_kernel_core::security::operator_config::RegionSection::resolve_from_env_and_disk()
        .home_region
}

impl HostConfig {
    pub fn load(path: &Path) -> Result<Self, HostConfigError> {
        Self::load_with(path, &|name| std::env::var(name).ok())
    }

    /// [`Self::load`] over an explicit environment lookup: the SSO mode check reads the names the
    /// process already holds, since a set variable fills what the file leaves out.
    pub fn load_with(
        path: &Path,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, HostConfigError> {
        Self::load_inner(path, env, true)
    }

    fn load_inner(
        path: &Path,
        env: &dyn Fn(&str) -> Option<String>,
        enforce_keep_days: bool,
    ) -> Result<Self, HostConfigError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| refuse(HostConfigKind::Missing, format!("{}: {e}", path.display())))?;
        let file: HostFile = toml::from_str(&text).map_err(|e| {
            refuse(
                HostConfigKind::Parse,
                format!("{}: {}", path.display(), crate::toml_reason::of(&text, &e)),
            )
        })?;
        let section = file.host;
        // Absolute, without resolving symlinks: the protected readers refuse a relative path and
        // check symlinks themselves.
        let dir = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let base = std::path::absolute(dir)
            .map_err(|e| refuse(HostConfigKind::Missing, format!("{}: {e}", path.display())))?;
        let base = base.as_path();
        let mut settings = Vec::new();
        for (key, env_name, _) in HOST_SETTINGS {
            if let Some(value) = setting(&section, key, base)? {
                if enforce_keep_days || *key != "audit_keep_days" {
                    validate_setting(key, &value)?;
                }
                settings.push((*env_name, value));
            }
        }
        // A held variable wins over the key, and it is a value this Host would run with: the
        // floor applies to it as to the key (a Host upgraded with `MAOS_AUDIT_KEEP_DAYS=90`).
        if enforce_keep_days {
            if let Some(value) = env("MAOS_AUDIT_KEEP_DAYS").filter(|value| !value.is_empty()) {
                validate_setting("audit_keep_days", &value)?;
            }
        }
        check_sso_modes(&settings, env)?;
        // A held variable overrides its key, as the overlay does: an empty one is refused, not
        // read as absent, so it can never lower a file threshold to the default.
        let signature_policy = maos_audit::signature::SignaturePolicy::from_lookup(&|name| {
            env(name).or_else(|| {
                settings
                    .iter()
                    .find(|(set, _)| *set == name)
                    .map(|(_, value)| value.clone())
            })
        })
        .and_then(|policy| policy.check_signers().map(|()| policy))
        .map_err(|why| refuse(HostConfigKind::Setting, why))?;
        let mut cast = Vec::with_capacity(section.spirits.len());
        for (index, entry) in section.spirits.iter().enumerate() {
            cast.push(admit_entry(index, entry, base)?);
        }
        // A listener is an online adapter: a build without them cannot serve it, and a
        // configured table is never silently ignored.
        #[cfg(not(feature = "online-adapters"))]
        if section.a2a.is_some() {
            return Err(refuse(
                HostConfigKind::A2aUnsupportedBuild,
                "[host.a2a] is configured, but this build has no online adapters (A2A v1.0 listener unsupported)",
            ));
        }
        let a2a = section
            .a2a
            .clone()
            .map(|table| crate::host_a2a::A2aHostConfig::admit(table, base))
            .transpose()?;
        let recheck = section
            .reach
            .clone()
            .map(|table| {
                table
                    .try_into::<ReachSection>()
                    .ok()
                    .filter(|reach| {
                        reach
                            .blocking_recheck_ms
                            .is_none_or(|ms| ms >= crate::host_a2a::MIN_BLOCKING_RECHECK_MS)
                    })
                    .ok_or_else(|| {
                        refuse(
                            HostConfigKind::A2a,
                            "[host.reach] takes blocking_recheck_ms, at least 50",
                        )
                    })
            })
            .transpose()?
            .and_then(|reach| reach.blocking_recheck_ms);
        let a2a = a2a.map(|mut a2a| {
            if let Some(ms) = recheck {
                a2a.blocking_recheck_ms = ms;
            }
            a2a
        });
        let foreign = foreign_grants(&section, &settings, path, env)?;
        let foreign_providers = foreign_providers(&section)?;
        let tasks = section
            .tasks
            .clone()
            .map(crate::host_tasks::TasksSettings::admit)
            .transpose()?
            .unwrap_or_default();
        // The off-host door is an online adapter too (TLS): never silently ignored.
        #[cfg(not(feature = "online-adapters"))]
        if section.remote_door.is_some() {
            return Err(refuse(
                HostConfigKind::RemoteDoorUnsupportedBuild,
                "[host.remote_door] is configured, but this build has no online adapters (the off-host operator door is unsupported)",
            ));
        }
        #[cfg(feature = "online-adapters")]
        let remote_door = section
            .remote_door
            .clone()
            .map(|table| crate::host_remote_door::RemoteDoorHostConfig::admit(table, base))
            .transpose()?;
        #[cfg(feature = "online-adapters")]
        if remote_door.is_some() {
            require_sso(&settings, env)?;
        }
        // The MCP face is an online adapter as well.
        #[cfg(not(feature = "online-adapters"))]
        if section.mcp.is_some() {
            return Err(refuse(
                HostConfigKind::Mcp,
                "[host.mcp] is configured, but this build has no online adapters (the MCP face is unsupported)",
            ));
        }
        #[cfg(feature = "online-adapters")]
        let mcp = section
            .mcp
            .clone()
            .map(|table| crate::host_mcp::McpHostConfig::admit(table, base))
            .transpose()?;
        // A task's actor is its caller's name: one name may not be a caller of both faces, or each would read the
        // other's tasks.
        #[cfg(feature = "online-adapters")]
        if let (Some(a2a), Some(mcp)) = (&a2a, &mcp) {
            if let Some(shared) = mcp
                .clients
                .iter()
                .find(|client| a2a.peers.iter().any(|peer| peer.name == client.name))
            {
                return Err(refuse(
                    HostConfigKind::Mcp,
                    format!(
                        "client {:?} is also an A2A peer name: give each face its own",
                        shared.name
                    ),
                ));
            }
        }
        let config = Self {
            path: path.to_path_buf(),
            section,
            settings,
            signature_policy,
            cast,
            a2a,
            foreign,
            foreign_providers,
            tasks,
            #[cfg(feature = "online-adapters")]
            remote_door,
            #[cfg(feature = "online-adapters")]
            mcp,
        };
        let topology: toml::Value = toml::from_str(&config.topology_toml())
            .map_err(|e| refuse(HostConfigKind::A2aPeer, e.to_string()))?;
        crate::topology::topology_a2a_peers(&topology).map_err(|e| {
            refuse(
                HostConfigKind::A2aPeer,
                e.replace("[[topology.a2a_peers]]", "[[host.a2a_peers]]"),
            )
        })?;
        Ok(config)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the Host file, or a directory above it, would fail the installer ownership rule
    /// (`operator_trust::read_installer_file`) while the file sets a key that can weaken a
    /// control. The file is read with a plain read and its keys fill any variable the process
    /// does not hold, so whoever can write it can lower those controls. Nothing is refused: a
    /// user-owned kit file is legitimate. `None` when the file is protected or sets no such key.
    #[must_use]
    pub fn exposure(&self) -> Option<HostFileExposure> {
        let keys = self.weakening_keys();
        if keys.is_empty() {
            return None;
        }
        let absolute = std::path::absolute(&self.path).unwrap_or_else(|_| self.path.clone());
        let why = crate::operator_trust::installer_protection(&absolute)?;
        Some(HostFileExposure { why, keys })
    }

    /// The keys this file sets that [`SETTING_CLASS`] marks as weakening, in file-table order.
    fn weakening_keys(&self) -> Vec<&'static str> {
        let mut keys: Vec<&'static str> = HOST_SETTINGS
            .iter()
            .filter(|(key, env, _)| {
                SETTING_CLASS.contains(&(*key, true))
                    && self.settings.iter().any(|(set, _)| set == env)
            })
            .map(|(key, _, _)| *key)
            .collect();
        if self.section.foreign_fs_roots.is_some() {
            keys.push("host.foreign_fs_roots");
        }
        if self.section.foreign_providers.is_some() {
            keys.push("host.foreign_providers");
        }
        if self.section.foreign_tools.is_some() {
            keys.push("host.foreign_tools");
        }
        if self.section.a2a.is_some() {
            keys.push("host.a2a");
        }
        if self.section.mcp.is_some() {
            keys.push("host.mcp");
        }
        if self.section.remote_door.is_some() {
            keys.push("host.remote_door");
        }
        if self.section.reach.is_some() {
            keys.push("host.reach");
        }
        keys
    }

    /// The accepted algorithms and required valid-signature count the Host applies to a head.
    pub fn signature_policy(&self) -> &maos_audit::signature::SignaturePolicy {
        &self.signature_policy
    }

    /// Verify a checkpoint head under this Host's policy: a thin call of
    /// [`maos_audit::note::verify_head`], the entry point itself. `maosctl` cannot call this
    /// method (`maos-bin` depends on `maos-cli`); it calls `maos_audit::note::verify_head` with
    /// `SignaturePolicy::from_env()`, so a policy set only in the Host file must also be exported
    /// to `maosctl`. Story 36.2-D's `maosctl audit resume --head` and the Host's checkpoint
    /// self-check go through that function; neither builds a policy of its own.
    ///
    /// # Errors
    /// The note breaks the grammar, names another origin, or fails the head policy.
    pub fn verify_head(
        &self,
        note: &[u8],
        trust: &maos_audit::trust_file::TrustFile,
    ) -> Result<maos_audit::note::VerifiedHead, maos_audit::note::HeadVerifyError> {
        maos_audit::note::verify_head(note, trust, &self.signature_policy)
    }

    /// The validated `[host.tasks]` table, or its defaults when the table is absent.
    /// The operator's `[host.foreign_fs_roots]` and `[host.foreign_tools]`.
    pub fn foreign_grants(&self) -> &crate::foreign::config::ForeignGrants {
        &self.foreign
    }

    /// The operator's `[host.foreign_providers]`.
    pub fn foreign_providers(
        &self,
    ) -> &[(
        maos_domain::host_grant::EgressDestination,
        crate::provider_kind::ProviderKind,
    )] {
        &self.foreign_providers
    }

    pub fn tasks(&self) -> &crate::host_tasks::TasksSettings {
        &self.tasks
    }

    /// The validated `[host.a2a]` table; `None` means the Host opens no A2A listener.
    pub fn a2a(&self) -> Option<&crate::host_a2a::A2aHostConfig> {
        self.a2a.as_ref()
    }

    /// The validated `[host.mcp]` table; `None` means the Host opens no MCP listener.
    #[cfg(feature = "online-adapters")]
    pub fn mcp(&self) -> Option<&crate::host_mcp::McpHostConfig> {
        self.mcp.as_ref()
    }

    /// The validated `[host.remote_door]` table; `None` means the Host serves no off-host door.
    #[cfg(feature = "online-adapters")]
    pub fn remote_door(&self) -> Option<&crate::host_remote_door::RemoteDoorHostConfig> {
        self.remote_door.as_ref()
    }

    pub fn cast(&self) -> &[CastSpirit] {
        &self.cast
    }

    /// The manifest members of the cast, as the topology entries `maos run` loads.
    pub fn manifest_entries(&self) -> Vec<TopologyEntry> {
        self.cast
            .iter()
            .filter_map(|spirit| match spirit {
                CastSpirit::Manifest(path) => Some(TopologyEntry {
                    manifest: path.to_string_lossy().into_owned(),
                    host: None,
                }),
                CastSpirit::Installed(_) => None,
            })
            .collect()
    }

    /// A cast member that boot refused is a typed refusal of the whole Host: the cast the
    /// file declares is the cast that runs, never a subset.
    pub fn installed_refusal(
        &self,
        code_of: &dyn Fn(&str) -> Option<&'static str>,
    ) -> Result<(), HostConfigError> {
        for spirit in &self.cast {
            if let CastSpirit::Installed(name) = spirit {
                if let Some(code) = code_of(name) {
                    return Err(refuse(
                        HostConfigKind::InstalledRefused,
                        format!("installed spirit '{name}' refused at boot: {code}"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The cast's manifest members as a `[topology]` document (what `maos run` would read).
    pub fn topology_toml(&self) -> String {
        let spirits: Vec<toml::Value> = self
            .manifest_entries()
            .into_iter()
            .map(|entry| {
                let mut row = toml::Table::new();
                row.insert("manifest".into(), entry.manifest.into());
                row.into()
            })
            .collect();
        let mut topology = toml::Table::new();
        topology.insert("spirits".into(), spirits.into());
        if !self.section.a2a_peers.is_empty() {
            topology.insert("a2a_peers".into(), self.section.a2a_peers.clone().into());
        }
        let mut root = toml::Table::new();
        root.insert("topology".into(), topology.into());
        root.to_string()
    }

    /// The installed members of the cast, picked from the registry inventory. A name the
    /// inventory does not hold is a typed refusal; unlisted installed Spirits do not boot.
    pub fn select_installed(
        &self,
        inventory: Vec<(String, PathBuf)>,
    ) -> Result<Vec<(String, PathBuf)>, HostConfigError> {
        let mut chosen = Vec::new();
        for spirit in &self.cast {
            let CastSpirit::Installed(name) = spirit else {
                continue;
            };
            let found = inventory.iter().find(|(held, _)| held == name);
            chosen.push(found.cloned().ok_or_else(|| {
                refuse(
                    HostConfigKind::InstalledMissing,
                    format!("installed spirit '{name}' is not in the registry"),
                )
            })?);
        }
        Ok(chosen)
    }

    /// The settings to place in the process environment: a key whose environment name is
    /// not already set. A set variable overrides the key (it is never overwritten).
    pub fn env_overlay(&self, is_set: &dyn Fn(&str) -> bool) -> Vec<(&'static str, String)> {
        self.settings
            .iter()
            .filter(|(env, _)| !is_set(env))
            .cloned()
            .collect()
    }

    /// What the process resolves for every `MAOS_*` name once this file is applied: `env` (the
    /// process environment as it stands) filled by [`Self::env_overlay`]. `maos serve` applies the
    /// overlay to the process; `maos verify --config` hands this view to its legs. One resolver, so
    /// the two agree by construction.
    pub fn effective_settings(
        &self,
        env: crate::effective_settings::EffectiveSettings,
    ) -> crate::effective_settings::EffectiveSettings {
        let overlay = self.env_overlay(&|name| env.is_set(name));
        env.filled_by(overlay)
    }

    /// D-22-1-05 A: an older file that disagrees with a key this file sets refuses the boot.
    /// `operator.toml` `[region]` against `region`; the provider recorded in `<home>/config.toml`
    /// (default `ring`) against the effective crypto provider (environment over key).
    pub fn reconcile_older_files(
        &self,
        env: &dyn Fn(&str) -> Option<String>,
        operator_toml: Option<&str>,
        config_toml: Option<&str>,
    ) -> Result<(), HostConfigError> {
        let older = |what: String| refuse(HostConfigKind::OlderFile, what);
        let table = |text: Option<&str>| text.and_then(|t| toml::from_str::<toml::Value>(t).ok());
        let canonical = |tag: &str| maos_domain::region::Region::canonicalize(tag).ok();
        if let Some(region) = self.section.region.as_deref() {
            let disk = table(operator_toml).and_then(|doc| {
                doc.get("region")?
                    .get("home_region")?
                    .as_str()
                    .map(str::to_owned)
            });
            if let Some(disk) = disk.filter(|disk| canonical(disk) != canonical(region)) {
                return Err(older(format!(
                    "region = {region} disagrees with operator.toml [region] home_region = {disk}"
                )));
            }
        }
        if let Some(provider) = env(ENV_CRYPTO).or_else(|| self.section.crypto_provider.clone()) {
            validate_setting("crypto_provider", &provider)?;
            let recorded = table(config_toml)
                .and_then(|doc| {
                    doc.get("crypto")?
                        .get("provider")?
                        .as_str()
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "ring".into());
            if recorded != provider {
                return Err(older(format!(
                    "crypto_provider = {provider} disagrees with the provider {recorded} recorded \
                     in <home>/config.toml"
                )));
            }
        }
        Ok(())
    }

    /// The `maos run` shape the Host boots as: the config file stands for the manifest.
    pub fn run_args(&self) -> crate::worker_spawn::RunArgs {
        crate::worker_spawn::RunArgs {
            manifest_path: self.path.to_string_lossy().into_owned(),
            live: false,
            once: false,
            scene: None,
            epic: None,
            parallel: 1,
        }
    }
}

/// A numeric Host key may be written as a TOML integer or a string; both reach the one
/// environment name as text.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum SettingValue {
    Number(i64),
    Text(String),
    List(Vec<String>),
}

/// The text a key reaches its environment name as: a number or string as written, a list of
/// comma-free elements joined with `,`, a path resolved against the Host file's directory, and for
/// `sso_jwks_file` the JSON the file holds. `Ok(None)` when the file leaves the key out.
fn setting(
    section: &HostSection,
    key: &str,
    base: &Path,
) -> Result<Option<String>, HostConfigError> {
    let bad = |why: &str| refuse(HostConfigKind::Setting, format!("{key}: {why}"));
    let scalar = |value: &Option<SettingValue>| match value {
        None => Ok(None),
        Some(SettingValue::Number(number)) => Ok(Some(number.to_string())),
        Some(SettingValue::Text(text)) => Ok(Some(text.clone())),
        Some(SettingValue::List(_)) => Err(bad("must be a single value, not an array")),
    };
    let list = |value: &Option<SettingValue>| match value {
        None => Ok(None),
        Some(SettingValue::List(items)) => {
            if items.is_empty() {
                return Err(bad("an array must hold at least one element"));
            }
            for item in items {
                if item.contains(',') {
                    return Err(bad("an element must not contain ','"));
                }
                if item.trim().is_empty() {
                    return Err(bad("an element must not be empty"));
                }
            }
            Ok(Some(items.join(",")))
        }
        Some(_) => Err(bad("must be an array of strings")),
    };
    let path = |value: &Option<String>| match value.as_deref() {
        None => Ok(None),
        Some("") => Err(bad("the path must not be empty")),
        Some(text) if Path::new(text).is_absolute() => Ok(Some(text.to_owned())),
        Some(text) => Ok(Some(base.join(text).to_string_lossy().into_owned())),
    };
    match key {
        "home" => Ok(section.home.clone()),
        "door_bind" => Ok(section.door_bind.clone()),
        "region" => Ok(section.region.clone()),
        "crypto_provider" => Ok(section.crypto_provider.clone()),
        "inference_mode" => Ok(section.inference_mode.clone()),
        "audit_rotate_bytes" => scalar(&section.audit_rotate_bytes),
        "audit_rotate_days" => scalar(&section.audit_rotate_days),
        "audit_keep_days" => scalar(&section.audit_keep_days),
        "audit_accept_algorithms" => list(&section.audit_accept_algorithms),
        "audit_required_signatures" => scalar(&section.audit_required_signatures),
        "audit_scrub_truncate_wait_secs" => scalar(&section.audit_scrub_truncate_wait_secs),
        "audit_checkpoint_interval_secs" => scalar(&section.audit_checkpoint_interval_secs),
        "audit_witnesses" => list(&section.audit_witnesses),
        "audit_witness_interval_secs" => scalar(&section.audit_witness_interval_secs),
        "audit_witness_timeout_secs" => scalar(&section.audit_witness_timeout_secs),
        "audit_witness_export_wait_secs" => scalar(&section.audit_witness_export_wait_secs),
        "budget_policy_file" => path(&section.budget_policy_file),
        "budget_refusal" => Ok(section.budget_refusal.clone()),
        "publisher_pins_file" => path(&section.publisher_pins_file),
        "outbound_private" => list(&section.outbound_private),
        "foreign_agents" => Ok(section.foreign_agents.map(|on| on.to_string())),
        "foreign_approval_hold_ms" => scalar(&section.foreign_approval_hold_ms),
        "foreign_acp_permission" => Ok(section.foreign_acp_permission.clone()),
        "foreign_operation_id_header" => {
            Ok(section.foreign_operation_id_header.map(|on| on.to_string()))
        }
        "sso_issuers" => list(&section.sso_issuers),
        "sso_audience" => Ok(section.sso_audience.clone()),
        "sso_jwks_file" => path(&section.sso_jwks_file)?
            .map(|file| read_jwks(key, &file))
            .transpose(),
        "sso_discovery_issuer" => Ok(section.sso_discovery_issuer.clone()),
        "sso_algs" => list(&section.sso_algs),
        "sso_jwks_ttl_secs" => scalar(&section.sso_jwks_ttl_secs),
        "sso_jwks_min_refresh_secs" => scalar(&section.sso_jwks_min_refresh_secs),
        _ => Ok(None),
    }
}

/// The two foreign-agent tables. A root may not reach this Host's own file, data root, policy and pin files or
/// archive, nor anything [`crate::foreign::config::protected_roots`] names; the same rule runs again at use.
fn foreign_grants(
    section: &HostSection,
    settings: &[(&'static str, String)],
    path: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<crate::foreign::config::ForeignGrants, HostConfigError> {
    let protected = if section.foreign_fs_roots.is_some() {
        let mut held = vec![
            std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
            maos_audit::default_archive_dir(),
        ];
        for name in [
            ENV_HOME,
            ENV_BUDGET_POLICY_FILE,
            ENV_PUBLISHER_PINS_FILE,
            "MAOS_T3_IMAGE_LOCK_PATH",
        ] {
            held.extend(env(name).filter(|v| !v.is_empty()).map(PathBuf::from));
            held.extend(
                settings
                    .iter()
                    .filter(|(set, _)| *set == name)
                    .map(|(_, value)| PathBuf::from(value)),
            );
        }
        // Without a home the credential directories are unknown, so no root can be cleared.
        let user_home = env("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                refuse(
                    HostConfigKind::Foreign,
                    "[host.foreign_fs_roots] needs HOME to know the credential directories",
                )
            })?;
        crate::foreign::config::protected_roots(Some(&user_home), &held)
    } else {
        Vec::new()
    };
    crate::foreign::config::ForeignGrants::admit(
        section.foreign_fs_roots.clone(),
        section.foreign_tools.clone(),
        &protected,
    )
    .map_err(|why| refuse(HostConfigKind::Foreign, why))
}

/// `[host.foreign_providers]`, each endpoint and its wire family. An endpoint is named once, however it is spelled.
fn foreign_providers(
    section: &HostSection,
) -> Result<
    Vec<(
        maos_domain::host_grant::EgressDestination,
        crate::provider_kind::ProviderKind,
    )>,
    HostConfigError,
> {
    let bad = |destination: &str, why: &str| {
        Err(refuse(
            HostConfigKind::Foreign,
            format!("[host.foreign_providers] {destination:?} {why}"),
        ))
    };
    let mut providers = Vec::new();
    for (destination, family) in section.foreign_providers.iter().flatten() {
        let Ok(endpoint) =
            maos_domain::host_grant::EgressDestination::try_from(destination.clone())
        else {
            return bad(destination, "is not host:port");
        };
        let Some(family) = crate::provider_kind::ProviderKind::parse(family) else {
            return bad(destination, "takes \"openai\" or \"anthropic\"");
        };
        if providers.iter().any(|(known, _)| *known == endpoint) {
            return bad(destination, "names an endpoint the table already has");
        }
        providers.push((endpoint, family));
    }
    Ok(providers)
}

/// The JSON a `sso_jwks_file` holds: at most 64 KiB, UTF-8, and it must parse as JSON. The
/// verifier's own rules (`from_static_jwks`) stay the authority on what the key set may contain.
fn read_jwks(key: &str, file: &str) -> Result<String, HostConfigError> {
    use std::io::Read;
    let bad = |why: String| refuse(HostConfigKind::Setting, format!("{key}: {why}"));
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|opened| opened.take(MAX_JWKS_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| bad(format!("cannot read {file}: {e}")))?;
    if bytes.len() as u64 > MAX_JWKS_BYTES {
        return Err(bad(format!("{file} is larger than {MAX_JWKS_BYTES} bytes")));
    }
    let text = String::from_utf8(bytes).map_err(|_| bad(format!("{file} is not UTF-8")))?;
    serde_json::from_str::<serde_json::Value>(&text)
        .map_err(|_| bad(format!("{file} is not JSON")))?;
    Ok(text)
}

/// Every `MAOS_SSO_*` name the Host file's `sso_*` keys map to.
const SSO_NAMES: &[&str] = &[
    ENV_SSO_ISSUERS,
    ENV_SSO_AUDIENCE,
    ENV_SSO_JWKS,
    ENV_SSO_DISCOVERY_ISSUER,
    ENV_SSO_ALGS,
    ENV_SSO_JWKS_TTL,
    ENV_SSO_JWKS_MIN_REFRESH,
];

/// Story 35.9 (D-35.9-07 A) — the off-host door takes the assertion as its only credential, so a
/// Host with no SSO configured at all (no `sso_*` key in the file and no `MAOS_SSO_*` name in the
/// environment) is refused `host_config_remote_door_sso`. Configured-but-down is not decided here:
/// the door binds and answers 503 until the verifier is healthy.
#[cfg(feature = "online-adapters")]
fn require_sso(
    settings: &[(&'static str, String)],
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(), HostConfigError> {
    let configured = SSO_NAMES
        .iter()
        .any(|name| settings.iter().any(|(set, _)| set == name) || env(name).is_some());
    if configured {
        return Ok(());
    }
    Err(refuse(
        HostConfigKind::RemoteDoorSso,
        "[host.remote_door] requires SSO: set the sso_* keys in the Host file or the MAOS_SSO_* names \
         in the environment; the off-host door accepts only a verified per-request assertion",
    ))
}

/// SSO is off when the file sets no `sso_*` key. Once it does, the effective configuration (the
/// environment fills what the file leaves out) must be exactly static (`sso_jwks_file`, issuers,
/// audience) or discovery (`sso_discovery_issuer`, issuers, audience); a tuning knob is for
/// discovery only. Any other combination refuses the boot.
fn check_sso_modes(
    settings: &[(&'static str, String)],
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(), HostConfigError> {
    let in_file = |name: &str| settings.iter().any(|(set, _)| *set == name);
    if !SSO_NAMES.iter().any(|name| in_file(name)) {
        return Ok(());
    }
    use crate::enterprise_identity::SsoDownReason as Down;
    let held = |name: &str| in_file(name) || env(name).is_some();
    // The verifier's own rules, in its order; the refusal text is the verifier's `SsoDownReason`.
    let reason = |down: Down| {
        refuse(
            HostConfigKind::Setting,
            format!("sso_* keys: {down} (from the Host file and the environment)"),
        )
    };
    let (jwks, discovery) = (held(ENV_SSO_JWKS), held(ENV_SSO_DISCOVERY_ISSUER));
    if jwks && discovery {
        return Err(reason(Down::KeySourcesConflict));
    }
    if !discovery && (held(ENV_SSO_JWKS_TTL) || held(ENV_SSO_JWKS_MIN_REFRESH)) {
        return Err(reason(Down::TuningWithoutDiscovery));
    }
    if !jwks && !discovery {
        return Err(reason(Down::Missing(ENV_SSO_JWKS)));
    }
    for name in [ENV_SSO_ISSUERS, ENV_SSO_AUDIENCE] {
        if !held(name) {
            return Err(reason(Down::Missing(name)));
        }
    }
    Ok(())
}

fn validate_setting(key: &str, value: &str) -> Result<(), HostConfigError> {
    let bad = |why: &str| refuse(HostConfigKind::Setting, format!("{key} = {value:?}: {why}"));
    if value.contains('\0') {
        // A key whose elements may be URLs (an operator can paste credentials into one) never echoes
        // the value: the refusal names the key and the element's position only.
        if matches!(
            key,
            "outbound_private" | "sso_discovery_issuer" | "sso_issuers"
        ) {
            let at = value
                .split(',')
                .position(|element| element.contains('\0'))
                .map_or(1, |index| index + 1);
            return Err(refuse(
                HostConfigKind::Setting,
                format!("{key}: element {at}: must not contain a NUL byte"),
            ));
        }
        return Err(bad("must not contain a NUL byte"));
    }
    match key {
        "home" if !Path::new(value).is_absolute() => Err(bad("must be an absolute path")),
        "door_bind" => match value.parse::<std::net::SocketAddr>() {
            Ok(addr) if addr.ip().is_loopback() => Ok(()),
            _ => Err(bad(
                "must be a loopback socket address, e.g. 127.0.0.1:7600",
            )),
        },
        "region" => maos_domain::region::Region::canonicalize(value)
            .map(|_| ())
            .map_err(|e| bad(&e.to_string())),
        "crypto_provider" => crate::crypto_provider::validate(value)
            .map(|_| ())
            .map_err(|e| bad(&e)),
        "inference_mode" if !matches!(value, "live" | "record" | "replay") => {
            Err(bad("must be live, record or replay"))
        }
        "budget_refusal" => crate::budget_gate::RefusalMode::parse(value)
            .map(|_| ())
            .map_err(|why| bad(&why)),
        // Each element goes through the domain grammar. The refusal names the element's position
        // and the rule, never the element: an operator may have pasted credentials into a URL.
        "outbound_private" => maos_domain::outbound_declaration::Declarations::parse(value)
            .map(|_| ())
            .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}"))),
        "foreign_approval_hold_ms" => crate::foreign::config::parse_approval_hold(value)
            .map(|_| ())
            .map_err(|why| bad(why)),
        "foreign_acp_permission" if !matches!(value, "reject" | "allow_once" | "ask") => {
            Err(bad("takes reject, allow_once or ask"))
        }
        "foreign_operation_id_header" if value != "true" => {
            Err(bad("takes only true; leave it out to tell nobody"))
        }
        "foreign_agents" if value != "true" => Err(bad(
            "takes only true; leave it out to refuse foreign agents",
        )),
        "sso_audience" | "sso_discovery_issuer" if value.trim().is_empty() => {
            Err(bad("must not be empty"))
        }
        "sso_jwks_ttl_secs" | "sso_jwks_min_refresh_secs"
            if value.trim().parse::<u64>().is_err() =>
        {
            Err(bad("must be a whole number of seconds"))
        }
        // E36 (OD-6 A): an algorithm the build does not implement, or a count outside 1 to 16,
        // refuses the boot; the same rule reads the environment names.
        "audit_accept_algorithms" => maos_audit::signature::SignaturePolicy::parse_accept(value)
            .map(|_| ())
            .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}"))),
        "audit_required_signatures" => {
            maos_audit::signature::SignaturePolicy::parse_required(value)
                .map(|_| ())
                .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}")))
        }
        "audit_witnesses" => maos_tlog::exchange::Witness::parse_list(value, 300)
            .map(|_| ())
            .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}"))),
        "audit_witness_interval_secs" => crate::witness_host::parse_interval(Some(value))
            .map(|_| ())
            .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}"))),
        "audit_witness_timeout_secs" => crate::witness_host::parse_timeout(Some(value))
            .map(|_| ())
            .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}"))),
        "audit_witness_export_wait_secs" => crate::witness_host::parse_export_wait(Some(value))
            .map(|_| ())
            .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}"))),
        "audit_scrub_truncate_wait_secs" => {
            maos_iac::adapter::transparency_log::parse_scrub_truncate_wait(value)
                .map(|_| ())
                .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}")))
        }
        "audit_checkpoint_interval_secs" => {
            maos_iac::adapter::transparency_log::parse_checkpoint_interval(value)
                .map(|_| ())
                .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}")))
        }
        // Story 22-6 (D-22-6-08 A): positive whole numbers; `audit_keep_days` never below the 184-day floor.
        "audit_rotate_bytes" | "audit_rotate_days" | "audit_keep_days" => {
            let env = HOST_SETTINGS
                .iter()
                .find(|(name, _, _)| *name == key)
                .map_or(key, |(_, env, _)| *env);
            maos_cli::audit_rotation::RotationPolicy::check(env, value)
                .map(|_| ())
                .map_err(|why| refuse(HostConfigKind::Setting, format!("{key}: {why}")))
        }
        _ => Ok(()),
    }
}

fn admit_entry(
    index: usize,
    entry: &CastEntry,
    base: &Path,
) -> Result<CastSpirit, HostConfigError> {
    let bad = |why: String| {
        refuse(
            HostConfigKind::CastEntry,
            format!("[[host.spirits]] entry {index}: {why}"),
        )
    };
    if entry.host.is_some() {
        return Err(refuse(
            HostConfigKind::CastHostKey,
            format!(
                "[[host.spirits]] entry {index} carries `host`: a cross-host delegation target is \
                 not a member of the standing cast"
            ),
        ));
    }
    let manifest = match (&entry.manifest, &entry.path, &entry.installed) {
        (Some(m), None, None) | (None, Some(m), None) => m,
        (None, None, Some(name)) if !name.is_empty() => {
            return Ok(CastSpirit::Installed(name.clone()));
        }
        _ => {
            return Err(bad(
                "declare exactly one of `manifest`/`path` or `installed`".into(),
            ))
        }
    };
    // Absolute, so the topology loader never re-bases it onto the config file's directory.
    let path = std::fs::canonicalize(base.join(manifest))
        .map_err(|e| bad(format!("cannot resolve manifest {manifest}: {e}")))?;
    let text = std::fs::read_to_string(&path)
        .map_err(|e| bad(format!("cannot read manifest {}: {e}", path.display())))?;
    let root: toml::Value = toml::from_str(&text).map_err(|e| {
        bad(format!(
            "manifest {} does not parse: {}",
            path.display(),
            crate::toml_reason::of(&text, &e)
        ))
    })?;
    if root.get("topology").is_some() {
        return Err(bad(format!(
            "{} is a [topology] manifest; list its Spirits in the Host file",
            path.display()
        )));
    }
    if root.get("class").is_none() && root.get("cli_wrapper").is_none() {
        return Err(bad(format!(
            "{} declares neither [class] nor [cli_wrapper]",
            path.display()
        )));
    }
    Ok(CastSpirit::Manifest(path))
}

#[cfg(test)]
mod tests {
    use super::{Absent, HOST_SETTINGS, HOST_TABLES, SETTING_CLASS};

    /// A setting added to `HOST_SETTINGS` without a weakening class fails here, as does a class
    /// for a key that no longer exists.
    #[test]
    fn every_host_setting_is_classified() {
        let mut declared: Vec<&str> = HOST_SETTINGS.iter().map(|(key, _, _)| *key).collect();
        let mut classified: Vec<&str> = SETTING_CLASS.iter().map(|(key, _)| *key).collect();
        declared.sort_unstable();
        classified.sort_unstable();
        assert_eq!(declared, classified);
    }

    /// Story 35.9 (D-35.9-01 A) — the absent class of every Host table. A table that is absent
    /// opens nothing; changing a class, or adding a table without one, fails here.
    #[test]
    fn every_table_has_the_absent_class_the_table_gives_it() {
        assert_eq!(
            HOST_TABLES,
            &[
                ("host.a2a", Absent::Closed),
                ("host.foreign_fs_roots", Absent::Closed),
                ("host.foreign_providers", Absent::Closed),
                ("host.foreign_tools", Absent::Closed),
                ("host.mcp", Absent::Closed),
                ("host.remote_door", Absent::Closed),
                (
                    "host.tasks",
                    Absent::Default(
                        "a 7-day replay window, 30-day result retention and a 1 GiB store"
                    ),
                ),
            ]
        );
    }

    /// AC5 — a build without online adapters refuses the table, and never silently ignores it.
    #[cfg(not(feature = "online-adapters"))]
    #[test]
    fn a_build_without_online_adapters_refuses_the_remote_door_table() {
        let dir = std::env::temp_dir().join(format!("maos-rd-unsupported-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("host.toml");
        std::fs::write(
            &file,
            "[host.remote_door]\nbind = \"127.0.0.1:7601\"\ntls_cert = \"c\"\ntls_key = \"k\"\n",
        )
        .unwrap();
        let error = super::HostConfig::load_with(&file, &|_| None).unwrap_err();
        assert_eq!(error.kind.as_str(), "remote_door_unsupported_build");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The C-2 table: every key's absent class, spelled out so a new key must be classed here too.
    const EXPECTED: &[(&str, Absent)] = &[
        ("home", Absent::Default("the data-root precedence")),
        ("door_bind", Absent::Closed),
        ("region", Absent::Default("unset: no region pinning")),
        ("crypto_provider", Absent::Default("ring")),
        (
            "inference_mode",
            Absent::Default(
                "deterministic unless a cassette selects replay or --live selects live",
            ),
        ),
        ("audit_rotate_bytes", Absent::Default("268435456")),
        ("audit_rotate_days", Absent::Default("30")),
        ("audit_keep_days", Absent::Closed),
        ("audit_accept_algorithms", Absent::Default("Ed25519")),
        ("audit_required_signatures", Absent::Default("1")),
        ("audit_scrub_truncate_wait_secs", Absent::Default("30")),
        ("audit_checkpoint_interval_secs", Absent::Default("60")),
        ("audit_witnesses", Absent::Closed),
        ("audit_witness_interval_secs", Absent::Default("300")),
        ("audit_witness_timeout_secs", Absent::Default("15")),
        ("audit_witness_export_wait_secs", Absent::Default("20")),
        ("budget_policy_file", Absent::Closed),
        ("budget_refusal", Absent::Warn),
        ("publisher_pins_file", Absent::Closed),
        ("outbound_private", Absent::Closed),
        ("foreign_agents", Absent::Closed),
        ("foreign_approval_hold_ms", Absent::Default("30000")),
        ("foreign_acp_permission", Absent::Default("reject")),
        ("foreign_operation_id_header", Absent::Closed),
        ("sso_issuers", Absent::Closed),
        ("sso_audience", Absent::Closed),
        ("sso_jwks_file", Absent::Closed),
        ("sso_discovery_issuer", Absent::Closed),
        ("sso_algs", Absent::Default("RS256,ES256")),
        ("sso_jwks_ttl_secs", Absent::Default("3600")),
        ("sso_jwks_min_refresh_secs", Absent::Default("30")),
    ];

    #[test]
    fn a_nul_in_a_url_bearing_setting_never_echoes_the_value() {
        for key in ["outbound_private", "sso_discovery_issuer", "sso_issuers"] {
            let value = "provider=https://a.example:443,mcp=https://user:hunter2@b.example:8443\0";
            let text = super::validate_setting(key, value)
                .expect_err(key)
                .to_string();
            assert!(
                !text.contains("hunter2") && !text.contains("b.example"),
                "{text}"
            );
            assert!(text.contains(key) && text.contains("element 2"), "{text}");
        }
        // Other keys keep their quoted value (a path or a mode is not a secret).
        let text = super::validate_setting("home", "/a\0b")
            .unwrap_err()
            .to_string();
        assert!(text.contains("home = "), "{text}");
    }

    #[test]
    fn every_key_has_the_absent_class_the_table_gives_it() {
        let declared: Vec<(&str, Absent)> = HOST_SETTINGS
            .iter()
            .map(|(key, _, absent)| (*key, *absent))
            .collect();
        assert_eq!(declared, EXPECTED);
    }

    /// v1.2.0 only: an absent `budget_refusal` means `warn`. The release after v1.2.0 flips this
    /// to `Absent::Closed` and changes this test deliberately (RELEASE-HOLDS row 35-4.a).
    #[test]
    fn warn_is_the_v1_2_0_default_of_budget_refusal() {
        let (_, env, absent) = HOST_SETTINGS
            .iter()
            .find(|(key, _, _)| *key == "budget_refusal")
            .expect("budget_refusal is a Host setting");
        assert_eq!(*env, "MAOS_BUDGET_REFUSAL");
        assert_eq!(*absent, Absent::Warn);
        assert_eq!(
            crate::budget_gate::BudgetGate::resolve(None, None)
                .expect("an absent switch resolves")
                .refusal(),
            crate::budget_gate::RefusalMode::Warn
        );
    }

    #[test]
    fn only_budget_refusal_may_warn_and_a_switch_key_is_closed_or_budget_refusal() {
        for (key, _, absent) in HOST_SETTINGS {
            assert!(
                *absent != Absent::Warn || *key == "budget_refusal",
                "{key} may not warn: only budget_refusal is the SQ-4 exception"
            );
        }
        let table = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../docs/controls/failure-modes.toml"),
        )
        .expect("the failure-mode table");
        let table: toml::Value = toml::from_str(&table).expect("the table parses");
        let controls = table["control"].as_array().expect("control rows");
        for control in controls {
            let Some(switch) = control.get("switch") else {
                continue;
            };
            let key = switch["key"].as_str().expect("switch key");
            let setting = HOST_SETTINGS
                .iter()
                .find(|(name, _, _)| *name == key)
                .unwrap_or_else(|| panic!("switch key {key} is not a Host setting"));
            assert!(
                setting.2 == Absent::Closed || key == "budget_refusal",
                "switch key {key} must be closed (or budget_refusal)"
            );
        }
    }
}
