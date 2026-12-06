//! Story 23-1 — the composition-root wiring of MCP OAuth (client-credentials) for ONE server.
//!
//! Configuration is operator-typed env (D-23-1-05 A, D-23-1-10 B), four names per server:
//! `MAOS_MCP_<S>_OAUTH_ISSUER` (any OAuth variable expresses OAuth intent),
//! `_OAUTH_CLIENT_ID`, `_OAUTH_ALLOW_PRIVATE`, and the client secret
//! `MAOS_MCP_<S>_OAUTH_CLIENT_SECRET`, which is read through the `SecretStore`
//! (`SecretKey::McpClientSecret`). Any refusal leaves only THAT server unconfigured for the
//! run (D-18-8-R1) and names a stable code, never a value.
//!
//! Every discovery, metadata and token request goes through
//! `PolicedIo<TimedHttp, BoundedResolver>` with a policy built from operator config only
//! (D-23-1-18 A): `strict()`, plus `allow_private` when the operator says so, plus plain
//! `http` to a literal loopback address only when the configured MCP URI AND issuer both are
//! such URLs. A remote server can never downgrade to `http`. One resolver per server
//! (D-23-1-19 A): a hung lookup for one server's hosts fails no other server.
//!
//! Without `online-adapters` an OAuth variable leaves the server unconfigured
//! (`oauth_unsupported_build`) and no OAuth code is linked.

#[cfg(not(feature = "online-adapters"))]
use std::sync::Arc;

use maos_domain::outbound::{OutboundPolicy, ResolveFailed, ResolveHost};
use maos_domain::ports::McpServer;
#[cfg(not(feature = "online-adapters"))]
use maos_domain::ports::{IoSubsystemPort, SecretStore};
#[cfg(not(feature = "online-adapters"))]
use maos_mcp::transport::streamable_http::StreamableHttpTransport;

/// The presence recorded while the composition root captured the secret store.
/// OAuth wiring never reads the secret from the environment a second time.
#[derive(Clone, Copy, Default)]
pub enum SecretEnv {
    #[default]
    Absent,
    Present,
    Invalid,
}

/// Non-secret environment reads are injected so tests need no process environment.
pub struct EnvReader<'a> {
    pub read: &'a dyn Fn(&str) -> Option<std::ffi::OsString>,
    pub secret: SecretEnv,
}

/// The stable codes of a refusal (typed warnings, never a value).
pub const BEARER_CONFLICT: &str = "oauth_bearer_conflict";
pub const CONFIG_INCOMPLETE: &str = "oauth_config_incomplete";
pub const CONFIG_INVALID: &str = "oauth_config_invalid";
pub const SECRET_UNAVAILABLE: &str = "oauth_secret_unavailable";
pub const UNSUPPORTED_BUILD: &str = "oauth_unsupported_build";

/// `MAOS_MCP_<S>_OAUTH_<field>`.
#[must_use]
pub fn env_name(server: McpServer, field: &str) -> String {
    format!("MAOS_MCP_{}_OAUTH_{field}", server.env_stem())
}

impl EnvReader<'_> {
    fn get(&self, server: McpServer, field: &str) -> Option<std::ffi::OsString> {
        (self.read)(&env_name(server, field))
    }

    fn read(&self, server: McpServer, field: &str) -> Result<Option<String>, &'static str> {
        self.get(server, field)
            .map(|value| value.into_string().map_err(|_| CONFIG_INVALID))
            .transpose()
    }
}

/// What the three non-secret variables say.
#[cfg_attr(not(feature = "online-adapters"), allow(dead_code))]
pub struct Settings {
    issuer: String,
    client_id: String,
    allow_private: bool,
}

/// `Ok(None)`: no OAuth variable is set. `Ok(Some)`: OAuth is on and complete (the secret is
/// checked by the caller). `Err`: a refusal code. A variable without the issuer is a refusal,
/// not a silent static path: the operator meant OAuth.
///
/// # Errors
/// [`CONFIG_INCOMPLETE`] or [`CONFIG_INVALID`].
#[cfg_attr(not(feature = "online-adapters"), allow(dead_code))]
pub fn read_settings(
    server: McpServer,
    env: EnvReader<'_>,
) -> Result<Option<Settings>, &'static str> {
    let issuer = env.read(server, "ISSUER")?;
    let client_id = env.read(server, "CLIENT_ID")?;
    let allow_private = env.read(server, "ALLOW_PRIVATE")?;
    if matches!(env.secret, SecretEnv::Invalid) {
        return Err(CONFIG_INVALID);
    }
    if issuer.is_none()
        && client_id.is_none()
        && allow_private.is_none()
        && matches!(env.secret, SecretEnv::Absent)
    {
        return Ok(None);
    }
    let issuer = issuer
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(CONFIG_INCOMPLETE)?;
    let client_id = client_id
        .filter(|value| !value.is_empty())
        .ok_or(CONFIG_INCOMPLETE)?;
    let allow_private = match allow_private.as_deref().map(str::trim) {
        None => false,
        Some(value) if value.eq_ignore_ascii_case("true") || value == "1" => true,
        Some(value) if value.eq_ignore_ascii_case("false") || value == "0" => false,
        Some(_) => return Err(CONFIG_INVALID),
    };
    Ok(Some(Settings {
        issuer: issuer.to_owned(),
        client_id,
        allow_private,
    }))
}

/// Story 23-9 (D-23-9-22 A) — the refusal codes of a static server's outbound policy, each
/// naming the setting that caused it (never a value).
pub const STATIC_ALLOW_PRIVATE_INVALID: &str = "mcp_static_allow_private_invalid";
pub const STATIC_URI_REFUSED: &str = "mcp_static_uri_refused";

/// A refused per-server outbound configuration: a stable code, the setting to change and, for
/// a vetted URI, the outbound class that refused it. Carries no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRefusal {
    pub code: &'static str,
    pub setting: String,
    pub outbound: Option<&'static str>,
}

impl std::fmt::Display for PolicyRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({}", self.code, self.setting)?;
        if let Some(class) = self.outbound {
            write!(f, ": {class}")?;
        }
        f.write_str(")")
    }
}

/// `MAOS_MCP_<S>_ALLOW_PRIVATE`: the static-server allowance (distinct from the OAuth
/// `_OAUTH_ALLOW_PRIVATE`; it does not make the server OAuth).
#[must_use]
pub fn static_allow_private_name(server: McpServer) -> String {
    format!("MAOS_MCP_{}_ALLOW_PRIVATE", server.env_stem())
}

/// The outbound policies of one Butler server's per-call views: the resource view always, the
/// OAuth view (discovery, metadata, token) only for an OAuth server.
#[derive(Debug, Clone, Copy)]
pub struct ServerPolicy {
    pub resource: OutboundPolicy,
    pub oauth: Option<OutboundPolicy>,
}

/// Boot-time stand-in that vets a URI's scheme and literal host class without any DNS: a name
/// is vetted per call, by the scoped resolver, against the same policy.
struct NamesVettedPerCall;

impl ResolveHost for NamesVettedPerCall {
    fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
        Ok(vec![std::net::IpAddr::V4(std::net::Ipv4Addr::new(
            1, 1, 1, 1,
        ))])
    }
}

/// The static-server `MAOS_MCP_<S>_ALLOW_PRIVATE` flag: absent is `false`, `1`/`true` and
/// `0`/`false` parse, anything else refuses.
fn static_allow_private(env: &EnvReader<'_>, server: McpServer) -> Result<bool, PolicyRefusal> {
    let name = static_allow_private_name(server);
    let invalid = |name: String| PolicyRefusal {
        code: STATIC_ALLOW_PRIVATE_INVALID,
        setting: name,
        outbound: None,
    };
    let Some(raw) = (env.read)(&name) else {
        return Ok(false);
    };
    match raw.to_str().map(str::trim) {
        Some(value) if value.eq_ignore_ascii_case("true") || value == "1" => Ok(true),
        Some(value) if value.eq_ignore_ascii_case("false") || value == "0" => Ok(false),
        _ => Err(invalid(name)),
    }
}

/// Story 23-9 (D-23-9-22 A) — the outbound policy of `server`'s per-call views.
///
/// An OAuth server keeps the per-server OAuth policy for both views. A **static** server is
/// `OutboundPolicy::strict()` plus loopback `http` literals, plus `MAOS_MCP_<S>_ALLOW_PRIVATE`
/// for private ranges; non-loopback plain `http`, link-local and reserved ranges are always
/// refused. A refused configuration is a typed [`PolicyRefusal`] the boot fails on.
///
/// # Errors
/// A [`PolicyRefusal`] naming the setting.
pub fn server_policy(
    server: McpServer,
    uri: &str,
    env: EnvReader<'_>,
) -> Result<ServerPolicy, PolicyRefusal> {
    let oauth_env = EnvReader {
        read: env.read,
        secret: env.secret,
    };
    let oauth = read_settings(server, oauth_env).map_err(|code| PolicyRefusal {
        code,
        setting: env_name(server, "ISSUER"),
        outbound: None,
    })?;
    if let Some(settings) = oauth {
        #[cfg(feature = "online-adapters")]
        {
            let policy = online::policy(&settings, uri);
            return Ok(ServerPolicy {
                resource: policy,
                oauth: Some(policy),
            });
        }
        #[cfg(not(feature = "online-adapters"))]
        {
            let _ = settings;
            return Err(PolicyRefusal {
                code: UNSUPPORTED_BUILD,
                setting: env_name(server, "ISSUER"),
                outbound: None,
            });
        }
    }
    let mut policy = OutboundPolicy::strict().allow_loopback_http();
    if static_allow_private(&env, server)? {
        policy = policy.allow_private();
    }
    policy
        .vet_url(uri, &NamesVettedPerCall)
        .map_err(|refusal| PolicyRefusal {
            code: STATIC_URI_REFUSED,
            setting: format!("MAOS_MCP_{}_URI", server.env_stem()),
            outbound: Some(refusal.code()),
        })?;
    Ok(ServerPolicy {
        resource: policy,
        oauth: None,
    })
}

/// Without `online-adapters`: OAuth is unsupported, so any OAuth variable refuses the server.
///
/// # Errors
/// [`UNSUPPORTED_BUILD`] when an OAuth variable is set.
#[cfg(not(feature = "online-adapters"))]
pub fn wire(
    _mcp_io: &Arc<dyn IoSubsystemPort>,
    _secrets: &dyn SecretStore,
    server: McpServer,
    _uri: &str,
    _has_bearer: bool,
    env: EnvReader<'_>,
) -> Result<Option<StreamableHttpTransport>, &'static str> {
    let set = !matches!(env.secret, SecretEnv::Absent)
        || ["ISSUER", "CLIENT_ID", "ALLOW_PRIVATE"]
            .iter()
            .any(|field| env.get(server, field).is_some());
    match set {
        true => Err(UNSUPPORTED_BUILD),
        false => Ok(None),
    }
}

#[cfg(feature = "online-adapters")]
pub use online::{build, wire, Wiring};

#[cfg(feature = "online-adapters")]
mod online {
    use std::sync::Arc;
    use std::time::Duration;

    use maos_domain::outbound::{OutboundPolicy, PolicedIo, ResolveHost};
    use maos_domain::ports::{IoSubsystemPort, McpServer, SecretKey, SecretStore};
    use maos_mcp::oauth::{
        is_loopback_http_literal, Clock, MonotonicClock, OAuthClient, OAuthConfig, DEFAULT_WAIT,
    };
    use maos_mcp::transport::streamable_http::StreamableHttpTransport;
    use maos_secrets::http_kms::{TimedHttp, Timeouts};

    use super::{
        read_settings, EnvReader, Settings, BEARER_CONFLICT, CONFIG_INCOMPLETE, CONFIG_INVALID,
        SECRET_UNAVAILABLE,
    };
    use crate::bounded_resolver::{BoundedResolver, RESOLVE_DEADLINE};

    /// The injected edges of one server's OAuth client: tests replace the resolver, the
    /// timeouts, the clock and the wait bound; production uses [`Wiring::production`].
    pub struct Wiring<R: ResolveHost> {
        pub resolver: R,
        pub timeouts: Timeouts,
        pub clock: Arc<dyn Clock>,
        pub wait: Duration,
    }

    impl Wiring<BoundedResolver> {
        /// The OS resolver (its own worker: one resolver per server, D-23-1-19 A),
        /// `TimedHttp` defaults (connect 2 s, I/O 2 s, overall 5 s, GET 2 s), a monotonic clock
        /// and a 10 s wait bound.
        #[must_use]
        pub fn production() -> Self {
            Self {
                resolver: BoundedResolver::os(RESOLVE_DEADLINE),
                timeouts: Timeouts::default(),
                clock: Arc::new(MonotonicClock::new()),
                wait: DEFAULT_WAIT,
            }
        }
    }

    /// The per-server policy, from operator config only (D-23-1-18 A).
    pub(super) fn policy(settings: &Settings, uri: &str) -> OutboundPolicy {
        let mut policy = OutboundPolicy::strict();
        if settings.allow_private {
            policy = policy.allow_private();
        }
        if is_loopback_http_literal(uri) && is_loopback_http_literal(&settings.issuer) {
            policy = policy.allow_loopback_http();
        }
        policy
    }

    /// Build one server's OAuth transport over an injected [`Wiring`].
    ///
    /// # Errors
    /// A refusal code when the configuration is not usable.
    pub fn build<R: ResolveHost + 'static>(
        mcp_io: Arc<dyn IoSubsystemPort>,
        uri: &str,
        client_secret: String,
        settings: &Settings,
        wiring: Wiring<R>,
    ) -> Result<StreamableHttpTransport, &'static str> {
        let config = OAuthConfig::new(
            uri.to_owned(),
            settings.issuer.clone(),
            settings.client_id.clone(),
            client_secret,
        );
        let policed = PolicedIo::new(
            TimedHttp::for_oauth(wiring.timeouts),
            wiring.resolver,
            policy(settings, uri),
        )
        .map_err(|_| CONFIG_INVALID)?;
        let client = OAuthClient::new(config, Arc::new(policed), wiring.clock, wiring.wait)
            .map_err(|_| CONFIG_INVALID)?;
        StreamableHttpTransport::with_oauth(mcp_io, client).map_err(|_| CONFIG_INVALID)
    }

    /// `Ok(None)`: this server does not use OAuth. `Ok(Some)`: its OAuth transport.
    ///
    /// # Errors
    /// A refusal code; the server is unconfigured for the run.
    pub fn wire(
        mcp_io: &Arc<dyn IoSubsystemPort>,
        secrets: &dyn SecretStore,
        server: McpServer,
        uri: &str,
        has_bearer: bool,
        env: EnvReader<'_>,
    ) -> Result<Option<StreamableHttpTransport>, &'static str> {
        let Some(settings) = read_settings(server, env)? else {
            return Ok(None);
        };
        if has_bearer {
            return Err(BEARER_CONFLICT);
        }
        let secret = secrets
            .get(SecretKey::McpClientSecret(server))
            .map_err(|_| SECRET_UNAVAILABLE)?
            .filter(|secret| !secret.is_empty())
            .ok_or(CONFIG_INCOMPLETE)?;
        build(
            Arc::clone(mcp_io),
            uri,
            secret,
            &settings,
            Wiring::production(),
        )
        .map(Some)
    }
}
