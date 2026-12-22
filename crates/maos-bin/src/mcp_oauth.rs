//! Story 23-1 — the composition-root wiring of MCP OAuth (client-credentials) for ONE server.
//!
//! Configuration is operator-typed env (D-23-1-05 A, D-23-1-10 B), four names per server:
//! `MAOS_MCP_<S>_OAUTH_ISSUER` (any OAuth variable expresses OAuth intent),
//! `_OAUTH_CLIENT_ID`, `_OAUTH_ALLOW_PRIVATE`, and the client secret
//! `MAOS_MCP_<S>_OAUTH_CLIENT_SECRET`, which is read through the `SecretStore`
//! (`SecretKey::McpClientSecret`). Any refusal leaves only THAT server unconfigured for the
//! run (D-18-8-R1) and names a stable code, never a value.
//!
//! Every discovery, metadata and token request goes through a `PolicedPort` the one factory
//! (`outbound_io::for_class`, class `mcp`, D-35.2-01 A: the OAuth issuer, metadata and token
//! endpoints are class `mcp` too) builds over `TimedHttp`, with a base policy built from operator
//! config only (D-23-1-18 A): `strict()`, plus `allow_private` when the operator says so, plus
//! plain `http` to a literal loopback address only when that flag is set and the configured MCP URI
//! AND issuer both are such URLs. Without the flag a loopback endpoint needs an
//! `mcp=scheme://host:port` declaration (`MAOS_OUTBOUND_PRIVATE`, Story 35.2); the declarations
//! add to the flag and neither narrows the other. A remote server can never downgrade to `http`.
//! One resolver per server (D-23-1-19 A): a hung lookup for one server's hosts fails no other
//! server.
//!
//! Without `online-adapters` an OAuth variable leaves the server unconfigured
//! (`oauth_unsupported_build`) and no OAuth code is linked.

#[cfg(not(feature = "online-adapters"))]
use maos_domain::outbound::PolicedPort;
use maos_domain::outbound::{Allowance, OutboundPolicy, ResolveFailed, ResolveHost};
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::McpServer;
#[cfg(not(feature = "online-adapters"))]
use maos_domain::ports::SecretStore;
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

/// The outbound policies of one MCP server's views: the resource view always, the OAuth view
/// (discovery, metadata, token) only for an OAuth server. `resource` and `oauth` are the base
/// flags (what the existing per-server flags admit); `declarations` are the operator's
/// `MAOS_OUTBOUND_PRIVATE` endpoints, which the factory adds for class `mcp`.
#[derive(Debug, Clone)]
pub struct ServerPolicy {
    pub resource: OutboundPolicy,
    pub oauth: Option<OutboundPolicy>,
    pub declarations: Declarations,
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
pub(crate) fn static_allow_private(
    env: &EnvReader<'_>,
    server: McpServer,
) -> Result<bool, PolicyRefusal> {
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
/// `OutboundPolicy::strict()`; `MAOS_MCP_<S>_ALLOW_PRIVATE` adds private ranges and loopback
/// `http` literals, and a declared `mcp` endpoint (Story 35.2) adds exactly itself. Without the
/// flag or a declaration a loopback or private URI is refused. Non-loopback plain `http`,
/// link-local and reserved ranges are always refused. A refused configuration is a typed
/// [`PolicyRefusal`] the boot fails on.
///
/// # Errors
/// A [`PolicyRefusal`] naming the setting.
pub fn server_policy(
    server: McpServer,
    uri: &str,
    env: EnvReader<'_>,
    declarations: &Declarations,
) -> Result<ServerPolicy, PolicyRefusal> {
    // Without `online-adapters` any OAuth variable, complete or not, is the unsupported build:
    // the same verdict `wire` gives, before an incomplete set is judged as a configuration.
    #[cfg(not(feature = "online-adapters"))]
    if oauth_variable_set(server, &env) {
        return Err(PolicyRefusal {
            code: UNSUPPORTED_BUILD,
            setting: env_name(server, "ISSUER"),
            outbound: None,
        });
    }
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
                declarations: declarations.clone(),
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
    let policy = crate::outbound_io::flag_policy(static_allow_private(&env, server)?);
    Allowance::new(policy, declarations.for_class(OutboundClass::Mcp))
        .vet_url(uri, &NamesVettedPerCall)
        .map_err(|refusal| PolicyRefusal {
            code: STATIC_URI_REFUSED,
            setting: format!("MAOS_MCP_{}_URI", server.env_stem()),
            outbound: Some(refusal.code()),
        })?;
    Ok(ServerPolicy {
        resource: policy,
        oauth: None,
        declarations: declarations.clone(),
    })
}

/// Whether any `MAOS_MCP_<S>_OAUTH_*` variable of `server` is set (the secret by presence only).
#[cfg(not(feature = "online-adapters"))]
fn oauth_variable_set(server: McpServer, env: &EnvReader<'_>) -> bool {
    !matches!(env.secret, SecretEnv::Absent)
        || ["ISSUER", "CLIENT_ID", "ALLOW_PRIVATE"]
            .iter()
            .any(|field| env.get(server, field).is_some())
}

/// Without `online-adapters`: OAuth is unsupported, so any OAuth variable refuses the server.
///
/// # Errors
/// [`UNSUPPORTED_BUILD`] when an OAuth variable is set.
#[cfg(not(feature = "online-adapters"))]
pub fn wire(
    _mcp_io: &PolicedPort,
    _secrets: &dyn SecretStore,
    server: McpServer,
    _uri: &str,
    _has_bearer: bool,
    env: EnvReader<'_>,
    _declarations: &Declarations,
) -> Result<Option<StreamableHttpTransport>, &'static str> {
    match oauth_variable_set(server, &env) {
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

    use maos_domain::outbound::{OutboundPolicy, PolicedPort, ResolveHost};
    use maos_domain::outbound_declaration::{Declarations, OutboundClass};
    use maos_domain::ports::{McpServer, SecretKey, SecretStore};
    use maos_mcp::oauth::{
        is_loopback_http_literal, Clock, MonotonicClock, OAuthClient, OAuthConfig, DEFAULT_WAIT,
    };
    use maos_mcp::transport::streamable_http::StreamableHttpTransport;
    use maos_secrets::timed_http::Timeouts;

    use super::{
        read_settings, EnvReader, Settings, BEARER_CONFLICT, CONFIG_INCOMPLETE, CONFIG_INVALID,
        SECRET_UNAVAILABLE,
    };
    use crate::bounded_resolver::{BoundedResolver, RESOLVE_DEADLINE};
    use crate::outbound_io::{for_class, Inner};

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

    /// The per-server base policy, from operator config only (D-23-1-18 A). Plain `http` to a
    /// loopback literal pair needs `ALLOW_PRIVATE` or an `mcp` declaration (Story 35.2).
    pub(super) fn policy(settings: &Settings, uri: &str) -> OutboundPolicy {
        let mut policy = OutboundPolicy::strict();
        if settings.allow_private {
            policy = policy.allow_private();
            if is_loopback_http_literal(uri) && is_loopback_http_literal(&settings.issuer) {
                policy = policy.allow_loopback_http();
            }
        }
        policy
    }

    /// Build one server's OAuth transport over an injected [`Wiring`].
    ///
    /// # Errors
    /// A refusal code when the configuration is not usable.
    pub fn build<R: ResolveHost + 'static>(
        mcp_io: PolicedPort,
        uri: &str,
        client_secret: String,
        settings: &Settings,
        wiring: Wiring<R>,
        declarations: &Declarations,
    ) -> Result<StreamableHttpTransport, &'static str> {
        let config = OAuthConfig::new(
            uri.to_owned(),
            settings.issuer.clone(),
            settings.client_id.clone(),
            client_secret,
        );
        let policed = for_class(
            OutboundClass::Mcp,
            declarations,
            wiring.resolver,
            policy(settings, uri),
            Inner::TimedHttpOAuth(wiring.timeouts),
        );
        let client = OAuthClient::new(config, policed, wiring.clock, wiring.wait)
            .map_err(|_| CONFIG_INVALID)?;
        StreamableHttpTransport::with_oauth(mcp_io, client).map_err(|_| CONFIG_INVALID)
    }

    /// `Ok(None)`: this server does not use OAuth. `Ok(Some)`: its OAuth transport.
    ///
    /// # Errors
    /// A refusal code; the server is unconfigured for the run.
    pub fn wire(
        mcp_io: &PolicedPort,
        secrets: &dyn SecretStore,
        server: McpServer,
        uri: &str,
        has_bearer: bool,
        env: EnvReader<'_>,
        declarations: &Declarations,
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
            mcp_io.clone(),
            uri,
            secret,
            &settings,
            Wiring::production(),
            declarations,
        )
        .map(Some)
    }
}
