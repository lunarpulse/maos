//! What the operator grants to foreign agents (Story 38.2): `[host.foreign_fs_roots]` maps the names a manifest
//! lists to host directories, and `[host.foreign_tools]` classifies the tools a manifest lists. Absent: nothing is
//! granted.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// `foreign_agents`: whether the two foreign forms are admitted at all. Absent: they are refused.
pub const AGENTS_ENV: &str = "MAOS_FOREIGN_AGENTS";

/// Whether the running Host admits foreign agents.
#[must_use]
pub fn agents_on() -> bool {
    std::env::var(AGENTS_ENV).is_ok_and(|value| value == "true")
}

/// `foreign_acp_permission`: how a foreign agent's permission requests are answered. Absent: `reject`.
pub const ACP_PERMISSION_ENV: &str = "MAOS_FOREIGN_ACP_PERMISSION";

/// `foreign_operation_id_header`: whether a declared loopback endpoint is told the Host's operation id. Absent: no.
pub const OPERATION_ID_HEADER_ENV: &str = "MAOS_FOREIGN_OPERATION_ID_HEADER";

/// # Errors
/// A set value other than `true`.
pub fn operation_id_header() -> Result<bool, &'static str> {
    match std::env::var_os(OPERATION_ID_HEADER_ENV) {
        None => Ok(false),
        Some(value) if value == "true" => Ok(true),
        Some(_) => Err("takes only true"),
    }
}

/// The key's value.
///
/// # Errors
/// Anything but `reject`, `allow_once` or `ask`.
#[cfg(feature = "network")]
pub fn parse_acp_permission(value: &str) -> Result<maos_acp::client::Policy, &'static str> {
    use maos_acp::client::Policy;
    match value {
        "reject" => Ok(Policy::Reject),
        "allow_once" => Ok(Policy::AllowOnce),
        "ask" => Ok(Policy::Ask),
        _ => Err("takes reject, allow_once or ask"),
    }
}

/// The running Host's permission policy.
///
/// # Errors
/// A set value that is no policy.
#[cfg(feature = "network")]
pub fn acp_permission() -> Result<maos_acp::client::Policy, &'static str> {
    match std::env::var(ACP_PERMISSION_ENV) {
        Ok(value) => parse_acp_permission(&value),
        Err(std::env::VarError::NotPresent) => Ok(maos_acp::client::Policy::Reject),
        Err(std::env::VarError::NotUnicode(_)) => Err("is not text"),
    }
}

/// `foreign_approval_hold_ms`: the longest a request is held. Absent: 30 s.
pub const APPROVAL_HOLD_ENV: &str = "MAOS_FOREIGN_APPROVAL_HOLD_MS";
/// The approval store's own window: a longer hold could never be released.
const MOST_HOLD_MS: u64 = 300_000;
const DEFAULT_HOLD_MS: u64 = 30_000;

/// # Errors
/// The rule a value breaks.
pub fn parse_approval_hold(value: &str) -> Result<std::time::Duration, &'static str> {
    value
        .parse()
        .ok()
        .filter(|ms| (1..=MOST_HOLD_MS).contains(ms))
        .map(std::time::Duration::from_millis)
        .ok_or("takes a whole number of milliseconds from 1 to 300000")
}

/// The running Host's hold window.
///
/// # Errors
/// A set value out of range.
pub fn approval_hold() -> Result<std::time::Duration, &'static str> {
    match std::env::var(APPROVAL_HOLD_ENV) {
        Ok(value) => parse_approval_hold(&value),
        Err(std::env::VarError::NotPresent) => {
            Ok(std::time::Duration::from_millis(DEFAULT_HOLD_MS))
        }
        Err(std::env::VarError::NotUnicode(_)) => Err("is not text"),
    }
}

/// Directories of the user's home that hold credentials or Host state.
const HOME_PROTECTED: [&str; 14] = [
    ".maos",
    ".config",
    ".local/share",
    ".local/state",
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".netrc",
    ".git-credentials",
    ".npmrc",
    ".cargo/credentials.toml",
];

/// System paths no root may reach: kernel interfaces, configuration and key stores, runtime sockets and the
/// system-wide MAOS state.
const SYSTEM_PROTECTED: [&str; 8] = [
    "/proc",
    "/sys",
    "/dev",
    "/etc",
    "/run",
    "/var/run",
    "/var/lib/maos",
    "/var/log/maos",
];

/// One granted root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsRoot {
    /// The directory, with every symlink resolved.
    pub path: PathBuf,
    /// Whether a manifest may name it as a write root.
    pub writable: bool,
}

/// The operator's two tables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForeignGrants {
    roots: BTreeMap<String, FsRoot>,
    /// The protected paths the roots were judged against at load, the Host file among them.
    protected: Vec<PathBuf>,
    tools: BTreeMap<String, ToolGrant>,
}

/// One entry of `[host.foreign_tools]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolGrant {
    /// `cost = "free"`. An entry without a cost classifies nothing: its tool is refused as unpriced.
    pub free: bool,
    /// The Host's MCP server and its tool that serve a WASM guest's call of this name (Story 38.8).
    pub route: Option<ToolRoute>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRoute {
    pub server: String,
    pub tool: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RootEntry {
    path: PathBuf,
    mode: Mode,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Ro,
    Rw,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolEntry {
    #[serde(default)]
    cost: Option<Cost>,
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    tool: Option<String>,
}

/// The one class this epic can prove: a tool that costs nothing.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Cost {
    Free,
}

/// The MCP servers a Host can be configured for (`MAOS_MCP_<SERVER>_URI`).
pub const MCP_SERVERS: [&str; 8] = [
    "calendar",
    "slack",
    "linear",
    "figma",
    "web",
    "arxiv",
    "github",
    "citation-graph",
];

/// Every path a root may not equal, contain or lie inside: the system paths, the credential locations of the
/// user's home and `held`, the directories and files this Host keeps its own state in.
#[must_use]
pub fn protected_roots(user_home: Option<&Path>, held: &[PathBuf]) -> Vec<PathBuf> {
    let mut protected: Vec<PathBuf> = SYSTEM_PROTECTED.iter().map(PathBuf::from).collect();
    if let Some(home) = user_home {
        protected.extend(HOME_PROTECTED.iter().map(|entry| home.join(entry)));
    }
    protected.extend(
        held.iter()
            .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.clone())),
    );
    // This program and what is installed beside it (the WASM runner, the foreign shim): an agent that could write
    // there would run on the Host.
    protected.extend(
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf)),
    );
    // A protected path reached through a symlink is protected under both names.
    let resolved: Vec<PathBuf> = protected
        .iter()
        .map(|path| resolved_as_far_as_it_exists(path))
        .filter(|path| !protected.contains(path))
        .collect();
    protected.extend(resolved);
    protected
}

/// `path` with its deepest existing ancestor resolved, so that a path not made yet is still held under a linked
/// parent.
fn resolved_as_far_as_it_exists(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|ancestor| {
            let resolved = std::fs::canonicalize(ancestor).ok()?;
            Some(match path.strip_prefix(ancestor) {
                Ok(rest) if !rest.as_os_str().is_empty() => resolved.join(rest),
                _ => resolved,
            })
        })
        .unwrap_or_else(|| path.to_path_buf())
}

/// [`protected_roots`] of the running Host: its data root, archive, log, budget policy and publisher pins.
#[must_use]
pub fn host_protected_roots() -> Vec<PathBuf> {
    let mut held = vec![maos_audit::default_archive_dir()];
    held.extend(maos_domain::operator_door::maos_home().ok().flatten());
    held.extend(crate::host_paths::transparency_log_path().ok());
    for name in [
        crate::budget_policy::POLICY_FILE_ENV,
        crate::publisher_trust::FILE_ENV,
        "MAOS_T3_IMAGE_LOCK_PATH",
    ] {
        held.extend(
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
        );
    }
    let user_home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    protected_roots(user_home.as_deref(), &held)
}

/// The first protected path `root` equals, contains or lies inside.
fn overlapped<'a>(root: &Path, protected: &'a [PathBuf]) -> Option<&'a Path> {
    protected
        .iter()
        .find(|held| root.starts_with(held) || held.starts_with(root))
        .map(PathBuf::as_path)
}

/// `path` resolved now, refused unless it is an existing directory clear of every protected path. Admission calls
/// this at configuration load, and a use calls it again: a symlink may have moved since.
///
/// # Errors
/// Why the directory cannot be granted.
pub fn resolve_root(path: &Path, protected: &[PathBuf]) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!("{}: not an absolute path", path.display()));
    }
    let resolved = std::fs::canonicalize(path)
        .map_err(|error| format!("{}: {}", path.display(), error.kind()))?;
    if !resolved.is_dir() {
        return Err(format!("{}: not a directory", path.display()));
    }
    match overlapped(&resolved, protected) {
        Some(held) => Err(format!(
            "{}: overlaps the protected path {}",
            resolved.display(),
            held.display()
        )),
        None => Ok(resolved),
    }
}

impl ForeignGrants {
    /// Both tables, each name and entry checked.
    ///
    /// # Errors
    /// The table, the name and the rule it breaks.
    pub fn admit(
        fs_roots: Option<toml::Value>,
        tools: Option<toml::Value>,
        protected: &[PathBuf],
    ) -> Result<Self, String> {
        let mut grants = Self::default();
        for (name, table) in entries("host.foreign_fs_roots", fs_roots)? {
            let key = format!("[host.foreign_fs_roots] {name:?}");
            if !maos_manifest::is_root_name(&name) {
                return Err(format!("{key}: a name is [a-z0-9_-]{{1,64}}"));
            }
            let entry: RootEntry = table
                .try_into()
                .map_err(|error| format!("{key}: {}", crate::toml_reason::value(&error)))?;
            let path =
                resolve_root(&entry.path, protected).map_err(|why| format!("{key}: {why}"))?;
            let writable = matches!(entry.mode, Mode::Rw);
            grants.roots.insert(name, FsRoot { path, writable });
        }
        // A directory inside a writable root can be replaced by whoever writes that root.
        for (name, inner) in &grants.roots {
            let outer = grants.roots.iter().find(|(_, outer)| {
                outer.writable && inner.path != outer.path && inner.path.starts_with(&outer.path)
            });
            if let Some((outer, _)) = outer {
                return Err(format!(
                    "[host.foreign_fs_roots] {name:?} lies inside the writable root {outer:?}"
                ));
            }
        }
        if !grants.roots.is_empty() {
            grants.protected = protected.to_vec();
        }
        for (name, table) in entries("host.foreign_tools", tools)? {
            let key = format!("[host.foreign_tools] {name:?}");
            if !maos_manifest::is_tool_name(&name) {
                return Err(format!("{key}: a tool name is [a-z0-9_.-]{{1,64}}"));
            }
            let ToolEntry { cost, server, tool } = table
                .try_into()
                .map_err(|error| format!("{key}: {}", crate::toml_reason::value(&error)))?;
            let route = match (server, tool) {
                (None, None) => None,
                (Some(server), Some(tool)) => {
                    if !MCP_SERVERS.contains(&server.as_str()) {
                        return Err(format!(
                            "{key}: server is one of {}",
                            MCP_SERVERS.join(", ")
                        ));
                    }
                    if tool.trim().is_empty() || tool.chars().any(char::is_control) {
                        return Err(format!("{key}: tool names the server's own tool"));
                    }
                    Some(ToolRoute { server, tool })
                }
                _ => return Err(format!("{key}: server and tool are given together")),
            };
            grants.tools.insert(
                name,
                ToolGrant {
                    free: matches!(cost, Some(Cost::Free)),
                    route,
                },
            );
        }
        Ok(grants)
    }

    /// The protected paths known when the roots were loaded.
    #[must_use]
    pub fn protected(&self) -> &[PathBuf] {
        &self.protected
    }

    /// The root the operator mapped `name` to.
    #[must_use]
    pub fn root(&self, name: &str) -> Option<&FsRoot> {
        self.roots.get(name)
    }

    /// Whether the operator classified `name` as costing nothing.
    #[must_use]
    pub fn is_free_tool(&self, name: &str) -> bool {
        self.tools.get(name).is_some_and(|grant| grant.free)
    }

    /// The MCP server and tool behind `name`, when the operator named them.
    #[must_use]
    pub fn tool_route(&self, name: &str) -> Option<&ToolRoute> {
        self.tools.get(name)?.route.as_ref()
    }

    /// Every server a free tool is served by.
    #[must_use]
    pub fn tool_servers(&self) -> BTreeSet<&str> {
        self.tools
            .values()
            .filter(|grant| grant.free)
            .filter_map(|grant| grant.route.as_ref())
            .map(|route| route.server.as_str())
            .collect()
    }
}

fn entries(key: &str, table: Option<toml::Value>) -> Result<toml::Table, String> {
    match table {
        None => Ok(toml::Table::new()),
        Some(toml::Value::Table(table)) => Ok(table),
        Some(_) => Err(format!("[{key}] is a table of names")),
    }
}
