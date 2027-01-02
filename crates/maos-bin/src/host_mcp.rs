//! Story 39.5 — the `[host.mcp]` table: the MCP face, typed and closed by default. Every shape error is a typed
//! `host_config_mcp` refusal that names the path or key and never a secret.
//!
//! ```toml
//! [host.mcp]
//! bind = "127.0.0.1:8444"
//! public_url = "https://host.example:8444"
//! tls_cert = "tls/server.pem"             # relative to the Host file
//! tls_key = "tls/server.key"              # a private file (0600)
//! # audience = "https://host.example:8444/mcp"   (the default)
//! # allowed_origins = []                          (none: only requests with no Origin)
//!
//! [[host.mcp.expose]]
//! alias = "writer"
//! spirit = "mira"
//!
//! [[host.mcp.client]]                     # nobody else is admitted
//! name = "acme"                           # also the actor of its tasks; not a name of an A2A peer
//! issuer = "https://idp.example"
//! subject = "agent-7"
//! # client_id = "cli-1"                   # pins the token's `azp` or `client_id`
//! aliases = ["writer"]
//! intents = ["mcp-task:run", "mcp-task:read"]
//!
//! [host.mcp.jwks]                         # an issuer with no entry is read through OIDC discovery
//! "https://idp.example" = "idp.jwks.json"
//!
//! [host.mcp.limits]                       # all optional, each at least 1
//! connections = 64
//! caller_in_flight = 4
//! rate_per_sec = 10
//! rate_burst = 20
//! caller_queued = 8
//! host_queued = 128
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::host_config::{refuse, HostConfigError, HostConfigKind};

/// The path the face serves under `public_url`.
pub const MCP_PATH: &str = "/mcp";
/// The consent intents of the face, as an operator grants them.
pub const INTENT_RUN: &str = crate::directed_task::INTENT_MCP_RUN;
pub const INTENT_READ: &str = "mcp-task:read";
pub const CLIENT_INTENTS: [&str; 2] = [INTENT_RUN, INTENT_READ];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct McpSection {
    bind: String,
    public_url: String,
    tls_cert: String,
    tls_key: String,
    audience: Option<String>,
    #[serde(default)]
    allowed_origins: Vec<String>,
    #[serde(default)]
    expose: Vec<ExposeEntry>,
    #[serde(default)]
    client: Vec<ClientEntry>,
    /// issuer → static JWKS file, relative to the Host file.
    #[serde(default)]
    jwks: BTreeMap<String, String>,
    #[serde(default)]
    limits: LimitsEntry,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClientEntry {
    name: String,
    issuer: String,
    subject: String,
    client_id: Option<String>,
    aliases: Vec<String>,
    intents: Vec<String>,
}

/// One enrolled caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpClient {
    pub name: String,
    pub issuer: String,
    pub subject: String,
    pub client_id: Option<String>,
    pub aliases: BTreeSet<String>,
    pub intents: BTreeSet<String>,
}

impl McpClient {
    /// Whether the operator granted this caller to run a task on any of its aliases.
    #[must_use]
    pub fn may_run(&self) -> bool {
        !self.aliases.is_empty() && self.intents.contains(INTENT_RUN)
    }

    /// What the operator accepts from this caller on `alias`: nothing for an alias it was not given.
    #[must_use]
    pub fn allowlists_for(&self, alias: &str) -> maos_a2a_core::ConsentAllowlists {
        maos_a2a_core::ConsentAllowlists {
            send_allowlist: Vec::new(),
            accept_allowlist: self
                .intents
                .iter()
                .filter(|_| self.aliases.contains(alias))
                .map(|intent| maos_domain::invariants::i8::A2AIntent::new(intent.as_str()))
                .collect(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExposeEntry {
    alias: String,
    spirit: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsEntry {
    connections: Option<u32>,
    caller_in_flight: Option<u32>,
    rate_per_sec: Option<u32>,
    rate_burst: Option<u32>,
    caller_queued: Option<u32>,
    host_queued: Option<u32>,
}

/// The operator's limits, each at least 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpLimits {
    pub connections: u32,
    pub caller_in_flight: u32,
    pub rate_per_sec: u32,
    pub rate_burst: u32,
    /// Queued and running `mcp` tasks per caller.
    pub caller_queued: u32,
    /// Queued and running `mcp` tasks across the Host.
    pub host_queued: u32,
}

impl Default for McpLimits {
    fn default() -> Self {
        Self {
            connections: 64,
            caller_in_flight: 4,
            rate_per_sec: 10,
            rate_burst: 20,
            caller_queued: 8,
            host_queued: 128,
        }
    }
}

impl McpLimits {
    /// `base` with the `mcp` origin's quotas set from this table.
    #[must_use]
    pub fn task_limits(
        &self,
        base: crate::directed_task::TaskLimits,
    ) -> crate::directed_task::TaskLimits {
        crate::directed_task::TaskLimits {
            mcp_caller: self.caller_queued as usize,
            mcp_host: self.host_queued as usize,
            ..base
        }
    }
}

/// The admitted table.
#[derive(Debug, Clone)]
pub struct McpHostConfig {
    pub bind: SocketAddr,
    pub public_url: String,
    pub tls_cert: PathBuf,
    pub tls_key_pem: crate::host_remote_door::KeyPem,
    /// The canonical URI of this MCP server: the only audience a token for it may name.
    pub audience: String,
    pub allowed_origins: Vec<String>,
    /// `(alias, spirit)`.
    pub expose: Vec<(String, String)>,
    pub clients: Vec<McpClient>,
    pub issuer_jwks: BTreeMap<String, PathBuf>,
    pub limits: McpLimits,
}

fn refuse_mcp(detail: impl Into<String>) -> HostConfigError {
    refuse(HostConfigKind::Mcp, detail)
}

impl McpHostConfig {
    /// # Errors
    /// A typed `host_config_mcp` refusal. Nothing is admitted on an error.
    pub fn admit(table: toml::Value, base: &Path) -> Result<Self, HostConfigError> {
        let section: McpSection = table
            .try_into()
            .map_err(|error| refuse_mcp(format!("[host.mcp]: {}", error.message())))?;
        // The shared helpers refuse under the A2A code: the detail is kept, the code is this table's.
        let relabel = |error: HostConfigError| refuse_mcp(format!("[host.mcp]: {}", error.detail));
        let bind: SocketAddr = section
            .bind
            .parse()
            .map_err(|_| refuse_mcp(format!("bind = {:?}: not an ip:port", section.bind)))?;
        if bind.port() == 0 {
            return Err(refuse_mcp("bind: port 0 is not a configured listener"));
        }
        let public_url = crate::host_a2a::admit_public_url(&section.public_url).map_err(relabel)?;
        // The face serves `<origin>/mcp`, and RFC 9728 puts its metadata relative to the origin.
        if public_url
            .split_once("://")
            .is_some_and(|(_, rest)| rest.contains('/'))
        {
            return Err(refuse_mcp(
                "public_url: an origin (scheme, host, port) with no path",
            ));
        }
        let tls_cert =
            crate::host_a2a::admit_file(base, "tls_cert", &section.tls_cert).map_err(relabel)?;
        let tls_key_pem = crate::host_remote_door::admit_key(base, &section.tls_key)
            .map_err(relabel)?
            .1;
        let audience = match section.audience.as_deref() {
            Some(audience) => {
                crate::host_a2a::admit_https_url("audience", audience, false).map_err(relabel)?
            }
            None => format!("{public_url}{MCP_PATH}"),
        };
        if section
            .allowed_origins
            .iter()
            .any(|origin| origin.is_empty() || origin == "*" || origin == "null")
        {
            return Err(refuse_mcp(
                "allowed_origins: name each origin; `*`, `null` and an empty entry are refused",
            ));
        }
        if section.expose.is_empty() {
            return Err(refuse_mcp(
                "no [[host.mcp.expose]]: a listener that offers no Spirit is refused",
            ));
        }
        let mut expose: Vec<(String, String)> = Vec::with_capacity(section.expose.len());
        for entry in section.expose {
            if entry.spirit.is_empty()
                || entry.spirit.len() > 128
                || entry.spirit.chars().any(char::is_control)
            {
                return Err(refuse_mcp(
                    "expose.spirit: empty, too long or control chars",
                ));
            }
            crate::host_a2a::check_name("expose.alias", &entry.alias, false).map_err(relabel)?;
            if expose
                .iter()
                .any(|(alias, spirit)| *alias == entry.alias || *spirit == entry.spirit)
            {
                return Err(refuse_mcp(
                    "each exposed Spirit has exactly one alias, listed once",
                ));
            }
            expose.push((entry.alias, entry.spirit));
        }
        let mut clients: Vec<McpClient> = Vec::with_capacity(section.client.len());
        for entry in section.client {
            crate::host_a2a::check_name("client.name", &entry.name, true).map_err(relabel)?;
            let issuer = crate::host_a2a::admit_https_url("client.issuer", &entry.issuer, true)
                .map_err(relabel)?;
            let name = entry.name;
            let printable = |text: &str| {
                !text.is_empty() && text.len() <= 256 && !text.chars().any(char::is_control)
            };
            if !printable(&entry.subject) || !entry.client_id.as_deref().is_none_or(printable) {
                return Err(refuse_mcp(format!(
                    "client {name:?}: subject or client_id is empty, too long or has control chars"
                )));
            }
            if clients.iter().any(|held| {
                held.name == name || (held.issuer == issuer && held.subject == entry.subject)
            }) {
                return Err(refuse_mcp(format!(
                    "client {name:?}: its name or its (issuer, subject) is listed twice"
                )));
            }
            if entry.aliases.is_empty()
                || entry
                    .aliases
                    .iter()
                    .any(|alias| !expose.iter().any(|(held, _)| held == alias))
            {
                return Err(refuse_mcp(format!(
                    "client {name:?}: aliases must name exposed aliases, at least one"
                )));
            }
            if entry.intents.is_empty()
                || entry
                    .intents
                    .iter()
                    .any(|intent| !CLIENT_INTENTS.contains(&intent.as_str()))
            {
                return Err(refuse_mcp(format!(
                    "client {name:?}: intents must be of {CLIENT_INTENTS:?}, at least one"
                )));
            }
            clients.push(McpClient {
                name,
                issuer,
                subject: entry.subject,
                client_id: entry.client_id,
                aliases: entry.aliases.into_iter().collect(),
                intents: entry.intents.into_iter().collect(),
            });
        }
        let mut issuer_jwks = BTreeMap::new();
        for (issuer, file) in &section.jwks {
            let issuer =
                crate::host_a2a::admit_https_url("jwks issuer", issuer, true).map_err(relabel)?;
            if !clients.iter().any(|client| client.issuer == issuer) {
                return Err(refuse_mcp(format!(
                    "jwks names issuer {issuer:?}, which no client uses"
                )));
            }
            let path = crate::host_a2a::admit_file(base, "jwks", file).map_err(relabel)?;
            if issuer_jwks.insert(issuer.clone(), path).is_some() {
                return Err(refuse_mcp(format!("jwks lists issuer {issuer:?} twice")));
            }
        }
        let defaults = McpLimits::default();
        let limits = McpLimits {
            connections: section.limits.connections.unwrap_or(defaults.connections),
            caller_in_flight: section
                .limits
                .caller_in_flight
                .unwrap_or(defaults.caller_in_flight),
            rate_per_sec: section.limits.rate_per_sec.unwrap_or(defaults.rate_per_sec),
            rate_burst: section.limits.rate_burst.unwrap_or(defaults.rate_burst),
            caller_queued: section
                .limits
                .caller_queued
                .unwrap_or(defaults.caller_queued),
            host_queued: section.limits.host_queued.unwrap_or(defaults.host_queued),
        };
        if [
            limits.connections,
            limits.caller_in_flight,
            limits.rate_per_sec,
            limits.rate_burst,
            limits.caller_queued,
            limits.host_queued,
        ]
        .contains(&0)
        {
            return Err(refuse_mcp("limits: each value is at least 1"));
        }
        Ok(Self {
            bind,
            public_url,
            tls_cert,
            tls_key_pem,
            audience,
            allowed_origins: section.allowed_origins,
            expose,
            clients,
            issuer_jwks,
            limits,
        })
    }
}
