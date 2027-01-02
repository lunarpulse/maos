#![forbid(unsafe_code)]

//! Story 23-5 (D-23-5-02, -04, -06, -16) — the `[host.a2a]` table: the operator's opt-in to
//! serve A2A v1.0 to outside agents.
//!
//! ```toml
//! [host.a2a]
//! bind = "127.0.0.1:7643"
//! public_url = "https://agents.example.com"      # https, or a literal loopback http
//! tls_cert = "tls/server.pem"                    # relative to the Host file
//! tls_key = "tls/server.key"
//! audience = "https://agents.example.com/a2a"    # optional; default: each interface URL
//!
//! [[host.a2a.expose]]
//! spirit = "mira"
//! alias = "mira"
//!
//! [[host.a2a.peer]]
//! name = "acme"
//! issuer = "https://idp.acme.example"            # issuer + subject ...
//! subject = "agent-7"
//! intents = { mira = ["a2a-task:send", "a2a-task:read"] }
//!
//! [[host.a2a.peer]]
//! name = "partner"
//! cert_fingerprint = "sha256:<64 hex>"           # ... or a client-certificate fingerprint
//! intents = { mira = ["a2a-task:read"] }
//!
//! [host.a2a.limits]                              # every key optional
//! peer_queued = 8
//! host_queued = 128
//! ```
//!
//! Absent table: the Host opens no listener. Present table: every rule below is a typed
//! `host_config_a2a` refusal, never a warning and never a default that widens access
//! (default deny: nothing exposed, no peer admitted, no intent granted).
//!
//! A table of `[[host.a2a.outbound]]` entries alone (no `bind`, `public_url`, TLS, `audience`,
//! `expose`, `peer` or `jwks`) is valid and opens no listener ([`A2aHostConfig::listens`]);
//! any inbound key makes it a listener table, and then every listener rule applies.

use crate::host_config::{refuse, HostConfigError, HostConfigKind};
use maos_a2a_core::{ConsentAllowlists, PeerCertFingerprint};
use maos_domain::invariants::i8::A2AIntent;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

/// The typed intent each v1.0 method carries (D-23-5-12 A).
pub const INTENT_SEND: &str = crate::directed_task::INTENT_A2A_SEND;
pub const INTENT_READ: &str = "a2a-task:read";
pub const INTENT_CANCEL: &str = "a2a-task:cancel";
/// Every intent an operator may grant an A2A peer.
pub const PEER_INTENTS: [&str; 3] = [INTENT_SEND, INTENT_READ, INTENT_CANCEL];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct A2aSection {
    bind: Option<String>,
    public_url: Option<String>,
    tls_cert: Option<String>,
    tls_key: Option<String>,
    audience: Option<String>,
    #[serde(default)]
    expose: Vec<ExposeEntry>,
    #[serde(default)]
    peer: Vec<PeerEntry>,
    #[serde(default)]
    limits: LimitsEntry,
    /// issuer → static JWKS file (relative to the Host file). An issuer with no entry is
    /// verified through 23-2 OIDC discovery.
    #[serde(default)]
    jwks: BTreeMap<String, String>,
    #[cfg(feature = "online-adapters")]
    #[serde(default)]
    outbound: Vec<OutboundEntry>,
    #[cfg(feature = "online-adapters")]
    #[serde(default)]
    outbound_allow_private: bool,
}

#[cfg(feature = "online-adapters")]
#[derive(Debug, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OutboundEntry {
    pub name: String,
    pub card_url: String,
    /// One pinned JWK. Exactly one of `key` and `keys`.
    pub key: Option<serde_json::Value>,
    /// One to three pinned JWKs, each with an optional `retire_after`.
    pub keys: Option<Vec<serde_json::Value>>,
    /// Require exactly this version of the peer's card.
    pub card_version: Option<String>,
    pub bearer_file: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExposeEntry {
    spirit: String,
    alias: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PeerEntry {
    name: String,
    issuer: Option<String>,
    subject: Option<String>,
    cert_fingerprint: Option<String>,
    #[serde(default)]
    intents: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsEntry {
    connections: Option<u32>,
    peer_in_flight: Option<u32>,
    rate_per_sec: Option<u32>,
    rate_burst: Option<u32>,
    blocking_wait_secs: Option<u64>,
    peer_blocking: Option<u32>,
    peer_queued: Option<u32>,
    host_queued: Option<u32>,
}

/// The operator's limits (defaults are D-23-5 Dev Notes values; each is `>= 1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct A2aLimits {
    pub connections: u32,
    pub peer_in_flight: u32,
    pub rate_per_sec: u32,
    pub rate_burst: u32,
    pub blocking_wait_secs: u64,
    pub peer_blocking: u32,
    /// Queued directed tasks per peer (D-23-5-22 A).
    pub peer_queued: u32,
    /// Queued and running directed tasks of origin `a2a` across the Host (D-23-5-22 A).
    pub host_queued: u32,
}

impl Default for A2aLimits {
    fn default() -> Self {
        Self {
            connections: 64,
            peer_in_flight: 4,
            rate_per_sec: 10,
            rate_burst: 20,
            blocking_wait_secs: 60,
            peer_blocking: 2,
            peer_queued: 8,
            host_queued: 128,
        }
    }
}

impl A2aLimits {
    /// `base` with the `a2a` origin's quotas set from this table (D-23-5-22 A).
    pub fn task_limits(
        &self,
        base: crate::directed_task::TaskLimits,
    ) -> crate::directed_task::TaskLimits {
        crate::directed_task::TaskLimits {
            a2a_peer: self.peer_queued as usize,
            a2a_host: self.host_queued as usize,
            ..base
        }
    }
}

/// One exposed Spirit: the public alias is all the outside ever sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A2aExpose {
    pub spirit: String,
    pub alias: String,
}

/// How a peer proves who it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum A2aCredential {
    Bearer { issuer: String, subject: String },
    Mtls { fingerprint: PeerCertFingerprint },
}

/// One admitted peer: its name (the task `actor`), credential and intents per alias.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A2aPeer {
    pub name: String,
    pub credential: A2aCredential,
    /// alias → granted intents (a subset of [`PEER_INTENTS`]); only exposed aliases.
    pub intents: BTreeMap<String, BTreeSet<String>>,
}

impl A2aPeer {
    /// This peer's ADR-012 allowlists on `alias`: its granted intents are the
    /// `accept_allowlist`. An alias it was not granted anything on is the empty allowlist
    /// (default deny).
    pub fn allowlists_for(&self, alias: &str) -> ConsentAllowlists {
        ConsentAllowlists {
            send_allowlist: Vec::new(),
            accept_allowlist: self
                .intents
                .get(alias)
                .map(|set| set.iter().map(|i| A2AIntent::new(i.as_str())).collect())
                .unwrap_or_default(),
        }
    }
}

/// A validated `[host.a2a]` table.
/// A blocking send re-reads its word this often unless `[host.reach]` says otherwise.
pub const DEFAULT_BLOCKING_RECHECK_MS: u64 = 250;
/// The smallest `blocking_recheck_ms` accepted.
pub const MIN_BLOCKING_RECHECK_MS: u64 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A2aHostConfig {
    pub bind: SocketAddr,
    /// No trailing slash; `<public_url>/a2a/<alias>` is an interface URL.
    pub public_url: String,
    pub tls_cert: PathBuf,
    pub tls_key: PathBuf,
    pub audience: Option<String>,
    pub expose: Vec<A2aExpose>,
    pub peers: Vec<A2aPeer>,
    pub limits: A2aLimits,
    /// `[host.reach] blocking_recheck_ms`: how often a blocking send re-reads its task's word.
    pub blocking_recheck_ms: u64,
    /// issuer → static JWKS file; every key is the issuer of a bearer peer.
    pub issuer_jwks: BTreeMap<String, PathBuf>,
    /// Whether this table opens the inbound listener. A table of `[[host.a2a.outbound]]`
    /// entries alone does not: its `bind`, `public_url` and TLS paths are then placeholders
    /// that nothing reads, and the composition root starts no listener for it.
    listens: bool,
    #[cfg(feature = "online-adapters")]
    outbound: Vec<OutboundEntry>,
    #[cfg(feature = "online-adapters")]
    outbound_allow_private: bool,
}

fn refuse_a2a(detail: impl Into<String>) -> HostConfigError {
    refuse(HostConfigKind::A2a, detail)
}

impl A2aHostConfig {
    /// Whether the Host opens the inbound listener for this table (see the module docs).
    pub fn listens(&self) -> bool {
        self.listens
    }

    /// The Spirit behind a public alias.
    pub fn spirit_for(&self, alias: &str) -> Option<&str> {
        self.expose
            .iter()
            .find(|entry| entry.alias == alias)
            .map(|entry| entry.spirit.as_str())
    }

    /// The peer named `name`.
    pub fn peer(&self, name: &str) -> Option<&A2aPeer> {
        self.peers.iter().find(|peer| peer.name == name)
    }

    /// The interface URL of `alias` (also the default bearer audience).
    pub fn interface_url(&self, alias: &str) -> String {
        format!("{}/a2a/{alias}", self.public_url)
    }

    /// Every audience a listener bearer may carry: the configured `audience`, else the
    /// interface URL of every exposed alias (the listener's per-alias default).
    pub fn effective_audiences(&self) -> Vec<String> {
        match &self.audience {
            Some(audience) => vec![audience.clone()],
            None => self
                .expose
                .iter()
                .map(|entry| self.interface_url(&entry.alias))
                .collect(),
        }
    }

    /// The audience a bearer for `alias` must carry: the configured `audience`, else that
    /// alias's interface URL; `None` when the alias is not exposed. It is always one of
    /// [`Self::effective_audiences`].
    pub fn audience_for(&self, alias: &str) -> Option<String> {
        self.spirit_for(alias)?;
        Some(
            self.audience
                .clone()
                .unwrap_or_else(|| self.interface_url(alias)),
        )
    }

    /// Refuse the boot when ANY effective audience equals the operator door's SSO audience
    /// (see [`refuse_door_audience`]).
    ///
    /// # Errors
    /// The typed `host_config_a2a` refusal.
    pub fn refuse_door_audience(&self, door_audience: Option<&str>) -> Result<(), HostConfigError> {
        self.effective_audiences()
            .iter()
            .try_for_each(|audience| refuse_door_audience(Some(audience), door_audience))
    }

    /// Parse and validate the table. `base` resolves relative TLS paths.
    pub(crate) fn admit(table: toml::Value, base: &Path) -> Result<Self, HostConfigError> {
        let section: A2aSection = table
            .try_into()
            .map_err(|e| refuse_a2a(format!("[host.a2a]: {}", crate::toml_reason::value(&e))))?;

        #[cfg(feature = "online-adapters")]
        let has_outbound = !section.outbound.is_empty();
        #[cfg(not(feature = "online-adapters"))]
        let has_outbound = false;
        // Outbound entries alone are a valid table that opens no listener; any inbound key
        // (or no outbound entry at all) makes it a listener table whose every rule applies.
        let listens = !has_outbound
            || section.bind.is_some()
            || section.public_url.is_some()
            || section.tls_cert.is_some()
            || section.tls_key.is_some()
            || section.audience.is_some()
            || !section.expose.is_empty()
            || !section.peer.is_empty()
            || !section.jwks.is_empty();
        let (bind, public_url, tls_cert, tls_key, audience) = if listens {
            let missing = |key: &str| refuse_a2a(format!("[host.a2a]: missing field `{key}`"));
            let raw_bind = section.bind.as_deref().ok_or_else(|| missing("bind"))?;
            let raw_url = section
                .public_url
                .as_deref()
                .ok_or_else(|| missing("public_url"))?;
            let raw_cert = section
                .tls_cert
                .as_deref()
                .ok_or_else(|| missing("tls_cert"))?;
            let raw_key = section
                .tls_key
                .as_deref()
                .ok_or_else(|| missing("tls_key"))?;
            let bind: SocketAddr = raw_bind
                .parse()
                .map_err(|_| refuse_a2a(format!("bind = {raw_bind:?}: not an ip:port")))?;
            if bind.port() == 0 {
                return Err(refuse_a2a("bind: port 0 is not a configured listener"));
            }
            let public_url = admit_public_url(raw_url)?;
            let tls_cert = admit_file(base, "tls_cert", raw_cert)?;
            let tls_key = admit_file(base, "tls_key", raw_key)?;
            let audience = section
                .audience
                .as_deref()
                .map(|audience| admit_https_url("audience", audience, false))
                .transpose()?;
            (bind, public_url, tls_cert, tls_key, audience)
        } else {
            (
                SocketAddr::from(([127, 0, 0, 1], 0)),
                String::new(),
                PathBuf::new(),
                PathBuf::new(),
                None,
            )
        };

        if listens && section.expose.is_empty() {
            return Err(refuse_a2a(
                "no [[host.a2a.expose]]: a listener that offers no Spirit is refused",
            ));
        }
        let mut expose: Vec<A2aExpose> = Vec::with_capacity(section.expose.len());
        for entry in &section.expose {
            if entry.spirit.is_empty()
                || entry.spirit.len() > 128
                || entry.spirit.chars().any(char::is_control)
            {
                return Err(refuse_a2a(
                    "expose.spirit: empty, too long or control chars",
                ));
            }
            check_name("expose.alias", &entry.alias, false)?;
            if expose.iter().any(|held| held.alias == entry.alias) {
                return Err(refuse_a2a(format!(
                    "expose.alias {:?} is listed twice",
                    entry.alias
                )));
            }
            if expose.iter().any(|held| held.spirit == entry.spirit) {
                return Err(refuse_a2a(
                    "each exposed Spirit must have exactly one alias",
                ));
            }
            expose.push(A2aExpose {
                spirit: entry.spirit.clone(),
                alias: entry.alias.clone(),
            });
        }

        if listens && section.peer.is_empty() {
            return Err(refuse_a2a(
                "no [[host.a2a.peer]]: a listener that admits no peer is refused",
            ));
        }
        let mut peers: Vec<A2aPeer> = Vec::with_capacity(section.peer.len());
        for entry in &section.peer {
            check_name("peer.name", &entry.name, true)?;
            if peers.iter().any(|held| held.name == entry.name) {
                return Err(refuse_a2a(format!(
                    "peer.name {:?} is listed twice",
                    entry.name
                )));
            }
            let credential = admit_credential(entry)?;
            if peers.iter().any(|held| held.credential == credential) {
                return Err(refuse_a2a(format!(
                    "peer {:?} repeats another peer's credential",
                    entry.name
                )));
            }
            let mut intents = BTreeMap::new();
            for (alias, granted) in &entry.intents {
                if !expose.iter().any(|held| &held.alias == alias) {
                    return Err(refuse_a2a(format!(
                        "peer {:?}: intents name alias {alias:?}, which is not exposed",
                        entry.name
                    )));
                }
                let mut set = BTreeSet::new();
                for intent in granted {
                    if !PEER_INTENTS.contains(&intent.as_str()) {
                        return Err(refuse_a2a(format!(
                            "peer {:?}: intent {intent:?} is not one of {PEER_INTENTS:?}",
                            entry.name
                        )));
                    }
                    set.insert(intent.clone());
                }
                if !set.is_empty() {
                    intents.insert(alias.clone(), set);
                }
            }
            if intents.is_empty() {
                return Err(refuse_a2a(format!(
                    "peer {:?} is granted no intent on any exposed alias",
                    entry.name
                )));
            }
            peers.push(A2aPeer {
                name: entry.name.clone(),
                credential,
                intents,
            });
        }

        let mut issuer_jwks = BTreeMap::new();
        for (issuer, file) in &section.jwks {
            let issuer = admit_https_url("jwks issuer", issuer, true)?;
            if !peers.iter().any(|peer| {
                matches!(&peer.credential, A2aCredential::Bearer { issuer: held, .. } if *held == issuer)
            }) {
                return Err(refuse_a2a(format!(
                    "jwks names issuer {issuer:?}, which no peer uses"
                )));
            }
            let path = admit_file(base, "jwks", file)?;
            if issuer_jwks.insert(issuer.clone(), path).is_some() {
                return Err(refuse_a2a(format!("jwks lists issuer {issuer:?} twice")));
            }
        }
        #[cfg(feature = "online-adapters")]
        let outbound = {
            let mut entries = section.outbound;
            let mut names = BTreeSet::new();
            for entry in &mut entries {
                check_name("outbound.name", &entry.name, true)?;
                if !names.insert(&entry.name) {
                    return Err(refuse_a2a("outbound peer name is listed twice"));
                }
                if let Some(path) = &mut entry.bearer_file {
                    *path = base.join(&*path);
                }
            }
            entries
        };
        let limits = admit_limits(&section.limits)?;
        Ok(Self {
            bind,
            public_url,
            tls_cert,
            tls_key,
            audience,
            expose,
            peers,
            limits,
            blocking_recheck_ms: DEFAULT_BLOCKING_RECHECK_MS,
            issuer_jwks,
            listens,
            #[cfg(feature = "online-adapters")]
            outbound,
            #[cfg(feature = "online-adapters")]
            outbound_allow_private: section.outbound_allow_private,
        })
    }

    /// The outbound peers, each bearer read with the checks the card key gets.
    ///
    /// # Errors
    /// A typed `host_config_a2a` refusal for an unusable bearer file or peer entry.
    #[cfg(feature = "online-adapters")]
    pub fn outbound_peers(
        &self,
    ) -> Result<Vec<crate::a2a_outbound::OutboundPeer>, HostConfigError> {
        use crate::a2a_outbound::OutboundPeer;
        let mut peers = Vec::with_capacity(self.outbound.len());
        for entry in &self.outbound {
            let bearer = match &entry.bearer_file {
                Some(path) => Some(read_outbound_bearer(path)?),
                None => None,
            };
            let keys = match (&entry.key, &entry.keys) {
                (Some(key), None) => std::slice::from_ref(key),
                (None, Some(keys)) => keys.as_slice(),
                _ => {
                    return Err(refuse_a2a(
                        crate::a2a_outbound::OutboundConfigError::Pins.to_string(),
                    ))
                }
            };
            peers.push(
                OutboundPeer::pinned(&entry.name, &entry.card_url, keys, bearer)
                    .map_err(|error| refuse_a2a(error.to_string()))?
                    .with_card_version(entry.card_version.clone()),
            );
        }
        Ok(peers)
    }

    /// The card URL of each `[[host.a2a.outbound]]` peer (the endpoints this Host reaches).
    #[cfg(feature = "online-adapters")]
    pub fn outbound_card_urls(&self) -> impl Iterator<Item = &str> {
        self.outbound.iter().map(|entry| entry.card_url.as_str())
    }

    /// `outbound_allow_private`: whether every outbound peer is admitted over private ranges and
    /// plain http to a literal loopback address (the flag the A2A outbound port is built with).
    #[cfg(feature = "online-adapters")]
    #[must_use]
    pub fn outbound_allow_private(&self) -> bool {
        self.outbound_allow_private
    }

    /// The issuers the A2A listener discovers keys from: a bearer peer's issuer with no static
    /// JWKS file (what `a2a_listener::build_verifiers` fetches over HTTP).
    #[cfg(feature = "online-adapters")]
    pub fn discovery_issuers(&self) -> std::collections::BTreeSet<&str> {
        self.peers
            .iter()
            .filter_map(|peer| match &peer.credential {
                A2aCredential::Bearer { issuer, .. } => Some(issuer.as_str()),
                A2aCredential::Mtls { .. } => None,
            })
            .filter(|issuer| !self.issuer_jwks.contains_key(*issuer))
            .collect()
    }

    #[cfg(feature = "online-adapters")]
    pub fn wire_outbound(
        &self,
        door: &crate::operator_door::OperatorDoor,
        declarations: &maos_domain::outbound_declaration::Declarations,
    ) -> Result<(), HostConfigError> {
        use crate::a2a_outbound::{outbound_port, A2aOutbound};
        if self.outbound.is_empty() {
            return Ok(());
        }
        let peers = self.outbound_peers()?;
        let io = outbound_port(self.outbound_allow_private, declarations);
        let floors = maos_domain::data_root::resolve("a2a").join("card-floor");
        let client = A2aOutbound::new(peers, io, door.a2a_verdict_sink(), floors)
            .map_err(|error| refuse_a2a(error.to_string()))?;
        door.set_a2a_outbound(std::sync::Arc::new(client));
        Ok(())
    }
}

fn admit_limits(entry: &LimitsEntry) -> Result<A2aLimits, HostConfigError> {
    let default = A2aLimits::default();
    let pick = |key: &str, value: Option<u32>, default: u32| match value {
        None => Ok(default),
        Some(0) => Err(refuse_a2a(format!("limits.{key} = 0: must be at least 1"))),
        Some(value) if value > 1_000_000 => Err(refuse_a2a(format!(
            "limits.{key} = {value}: above the 1,000,000 ceiling"
        ))),
        Some(value) => Ok(value),
    };
    let blocking_wait_secs = match entry.blocking_wait_secs {
        None => default.blocking_wait_secs,
        Some(secs) if (1..=3600).contains(&secs) => secs,
        Some(secs) => {
            return Err(refuse_a2a(format!(
                "limits.blocking_wait_secs = {secs}: expected 1..=3600"
            )))
        }
    };
    let limits = A2aLimits {
        connections: pick("connections", entry.connections, default.connections)?,
        peer_in_flight: pick(
            "peer_in_flight",
            entry.peer_in_flight,
            default.peer_in_flight,
        )?,
        rate_per_sec: pick("rate_per_sec", entry.rate_per_sec, default.rate_per_sec)?,
        rate_burst: pick("rate_burst", entry.rate_burst, default.rate_burst)?,
        blocking_wait_secs,
        peer_blocking: pick("peer_blocking", entry.peer_blocking, default.peer_blocking)?,
        peer_queued: pick("peer_queued", entry.peer_queued, default.peer_queued)?,
        host_queued: pick("host_queued", entry.host_queued, default.host_queued)?,
    };
    if limits.host_queued > 256 {
        return Err(refuse_a2a(
            "limits.host_queued above 256: the a2a origin may hold at most half of the \
             Host's 512 task slots, so the operator's door always has room",
        ));
    }
    // The registry's limits are not reachable here: the table is validated at load, before
    // any registry exists, and the composition root always builds the registry from
    // `TaskLimits::default()` as the base (`task_limits` only overlays the `a2a` quotas), so
    // the default room is the room the Host applies.
    let room = crate::directed_task::TaskLimits::default().outside_spirit_room();
    if limits.peer_queued as usize > room {
        return Err(refuse_a2a(format!(
            "limits.peer_queued = {} exceeds {room}: the a2a origin may hold at most half of one \
             Spirit's {} queue slots, so peers together can never take the door's half",
            limits.peer_queued,
            crate::directed_task::TaskLimits::default().per_spirit,
        )));
    }
    if limits.peer_queued > limits.host_queued {
        return Err(refuse_a2a(
            "limits.peer_queued exceeds limits.host_queued: a peer cap above the Host cap",
        ));
    }
    Ok(limits)
}

/// A peer or alias name: lowercase ASCII, digits, `-`; peers may also use `_` and `.`.
pub(crate) fn check_name(what: &str, value: &str, peer: bool) -> Result<(), HostConfigError> {
    let ok_char = |c: char| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || (peer && (c == '_' || c == '.'))
    };
    let starts_ok = value
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if value.is_empty() || value.len() > 63 || !starts_ok || !value.chars().all(ok_char) {
        return Err(refuse_a2a(format!(
            "{what} = {value:?}: expected 1..=63 chars of [a-z0-9-]{}, starting alphanumeric",
            if peer { "_." } else { "" }
        )));
    }
    Ok(())
}

fn admit_credential(entry: &PeerEntry) -> Result<A2aCredential, HostConfigError> {
    let name = &entry.name;
    match (&entry.issuer, &entry.subject, &entry.cert_fingerprint) {
        (Some(issuer), Some(subject), None) => {
            let issuer = admit_https_url("peer.issuer", issuer, true)?;
            if subject.is_empty() || subject.len() > 256 || subject.chars().any(char::is_control) {
                return Err(refuse_a2a(format!(
                    "peer {name:?}: subject is empty, too long or has control chars"
                )));
            }
            Ok(A2aCredential::Bearer {
                issuer,
                subject: subject.clone(),
            })
        }
        (None, None, Some(fingerprint)) => {
            let fingerprint = PeerCertFingerprint::parse(fingerprint).ok_or_else(|| {
                refuse_a2a(format!(
                    "peer {name:?}: cert_fingerprint must be sha256:<64 hex>"
                ))
            })?;
            Ok(A2aCredential::Mtls { fingerprint })
        }
        _ => Err(refuse_a2a(format!(
            "peer {name:?} needs exactly one credential: issuer + subject, or cert_fingerprint"
        ))),
    }
}

/// `public_url`: https, or http only to a literal loopback address. No userinfo, query or
/// fragment; a trailing `/` is dropped.
pub(crate) fn admit_public_url(url: &str) -> Result<String, HostConfigError> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| refuse_a2a(format!("public_url = {url:?}: not an absolute URL")))?;
    let host = authority_host(rest)
        .ok_or_else(|| refuse_a2a(format!("public_url = {url:?}: bad authority")))?;
    match scheme {
        "https" => {}
        "http" if is_literal_loopback(host) => {}
        _ => {
            return Err(refuse_a2a(format!(
                "public_url = {url:?}: must be https (http only for a literal loopback address)"
            )))
        }
    }
    admit_url_shape("public_url", url)
}

/// An https URL (an `http` one only when `allow_loopback_http` and a literal loopback host).
pub(crate) fn admit_https_url(
    what: &str,
    url: &str,
    allow_loopback_http: bool,
) -> Result<String, HostConfigError> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| refuse_a2a(format!("{what} = {url:?}: not an absolute URL")))?;
    let host = authority_host(rest)
        .ok_or_else(|| refuse_a2a(format!("{what} = {url:?}: bad authority")))?;
    let ok =
        scheme == "https" || (allow_loopback_http && scheme == "http" && is_literal_loopback(host));
    if !ok {
        return Err(refuse_a2a(format!("{what} = {url:?}: must be https")));
    }
    admit_url_shape(what, url)
}

fn admit_url_shape(what: &str, url: &str) -> Result<String, HostConfigError> {
    if url.len() > 2048
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
        || url.contains(['?', '#'])
    {
        return Err(refuse_a2a(format!(
            "{what} = {url:?}: no query, fragment, whitespace or control chars"
        )));
    }
    Ok(url.trim_end_matches('/').to_owned())
}

/// The host of `authority[/path]`; `None` for userinfo, an empty host or a bad port.
fn authority_host(rest: &str) -> Option<&str> {
    let authority = rest.split('/').next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let (host, tail) = stripped.split_once(']')?;
        (host, tail.strip_prefix(':'))
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return None;
    }
    if let Some(port) = port {
        port.parse::<u16>().ok()?;
    }
    Some(host)
}

fn is_literal_loopback(host: &str) -> bool {
    host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

pub(crate) fn admit_file(base: &Path, key: &str, value: &str) -> Result<PathBuf, HostConfigError> {
    if value.is_empty() {
        return Err(refuse_a2a(format!("{key} is empty")));
    }
    let path = Path::new(value);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    };
    let readable = std::fs::metadata(&path).is_ok_and(|meta| meta.is_file())
        && std::fs::File::open(&path).is_ok();
    if readable {
        Ok(path)
    } else {
        Err(refuse_a2a(format!(
            "{key} = {}: not a readable file",
            path.display()
        )))
    }
}

/// The Host's task limits: `base` with the `a2a` origin's quotas from `[host.a2a]` when the
/// table is present; `base` unchanged otherwise (no table, no change).
pub fn task_limits(
    config: Option<&A2aHostConfig>,
    base: crate::directed_task::TaskLimits,
) -> crate::directed_task::TaskLimits {
    config.map_or(base, |config| config.limits.task_limits(base))
}

/// The byte cap of an outbound bearer file.
#[cfg(feature = "online-adapters")]
const OUTBOUND_BEARER_LIMIT: usize = 4096;

/// The token in an outbound bearer file: a private regular file (not a symlink, no group or
/// other mode bits), at most 4,096 bytes, trailing newlines trimmed, never empty.
///
/// # Errors
/// A typed `host_config_a2a` refusal; it never carries the token.
#[cfg(feature = "online-adapters")]
pub fn read_outbound_bearer(path: &Path) -> Result<String, HostConfigError> {
    let bytes = read_private_file(path, OUTBOUND_BEARER_LIMIT)
        .map_err(|error| refuse_a2a(format!("outbound bearer file: {error}")))?
        .ok_or_else(|| refuse_a2a("outbound bearer file unreadable"))?;
    let mut token = String::from_utf8(bytes)
        .map_err(|_| refuse_a2a("outbound bearer file is not UTF-8 text"))?;
    token.truncate(token.trim_end_matches(['\r', '\n']).len());
    if token.is_empty() {
        return Err(refuse_a2a("outbound bearer file is empty"));
    }
    Ok(token)
}

/// The bytes of a private file, `None` when it does not exist. A symlink, a non-regular
/// file, a file with any group or other mode bit, or one longer than `limit` bytes is a
/// refusal. The checks run on the opened handle too, so a swap between check and open is
/// caught.
///
/// # Errors
/// The reason, naming the path and never the content.
#[cfg(feature = "online-adapters")]
pub(crate) fn read_private_file(path: &Path, limit: usize) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read as _;
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !meta.is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(format!(
                "{}: mode {:o} lets others read it; expected 0600",
                path.display(),
                meta.permissions().mode() & 0o777
            ));
        }
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let opened = file
            .metadata()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if !opened.is_file()
            || opened.dev() != meta.dev()
            || opened.ino() != meta.ino()
            || opened.mode() & 0o077 != 0
        {
            return Err(format!("{}: changed while being opened", path.display()));
        }
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > limit {
        return Err(format!("{}: exceeds {limit} bytes", path.display()));
    }
    Ok(Some(bytes))
}

/// The audience of a listener bearer must not be the operator door's SSO audience: with a
/// shared identity provider a door assertion for a listed peer's subject would otherwise
/// authenticate at the A2A port (token confusion, D-23-5-17 A). Pure: the caller reads
/// `MAOS_SSO_AUDIENCE`, `HostConfig::load` reads no environment.
///
/// # Errors
/// The typed `host_config_a2a` refusal when both are set and equal (a trailing `/` ignored).
pub fn refuse_door_audience(
    audience: Option<&str>,
    door_audience: Option<&str>,
) -> Result<(), HostConfigError> {
    match (audience, door_audience) {
        (Some(audience), Some(door))
            if audience.trim_end_matches('/') == door.trim().trim_end_matches('/') =>
        {
            Err(refuse_a2a(
                "audience equals the operator door's SSO audience (MAOS_SSO_AUDIENCE): a door \
                 assertion would authenticate at the A2A port; configure a distinct audience",
            ))
        }
        _ => Ok(()),
    }
}
