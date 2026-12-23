//! Story 35.2 (AD-18, C-3) — the Host's one place for outbound HTTP policy.
//!
//! Two things live here. The resolver of the operator's endpoint declarations
//! ([`declarations_from_env`]), and the one factory ([`for_class`]) that builds an inner HTTP
//! adapter and returns it as a `maos_domain::outbound::PolicedPort`, the only type an HTTP
//! consumer constructor accepts. No other production file constructs an inner adapter for a
//! class this file serves, so "mediated or refused" is a property of the call graph.
//! [`configured_endpoints`] lists what the Host is configured to reach, for the upgrade report.

use maos_domain::outbound_declaration::{DeclarationError, Declarations, OutboundClass};
use std::ffi::OsString;

/// The hosted vendors' fixed base URLs (the composition root's, never a literal elsewhere).
pub const ANTHROPIC_ENDPOINT: &str = "https://api.anthropic.com";
pub const OPENAI_ENDPOINT: &str = "https://api.openai.com";
pub const GEMINI_ENDPOINT: &str = "https://generativelanguage.googleapis.com";
pub const KIMI_ENDPOINT: &str = "https://api.moonshot.ai";
/// Ollama's default endpoint, a literal loopback address: a name over plain `http` is refused by
/// the policy, so the default is only reachable when `provider=http://127.0.0.1:11434` is declared.
pub const OLLAMA_DEFAULT: &str = "http://127.0.0.1:11434";

/// The environment name the Host key `outbound_private` reaches.
pub const DECLARATIONS_ENV: &str = "MAOS_OUTBOUND_PRIVATE";

/// `MAOS_OUTBOUND_PRIVATE` is set but does not declare what the grammar allows. Names the variable
/// and the position of the refused element; never carries the element.
#[derive(Clone, PartialEq, Eq)]
pub struct DeclarationsEnvError {
    detail: String,
}

impl DeclarationsEnvError {
    /// The refusal text: the variable name first, then why.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl std::fmt::Display for DeclarationsEnvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{DECLARATIONS_ENV}: {}", self.detail)
    }
}

/// `main` prints an error it returns with `Debug`; the refusal must read as its text there.
impl std::fmt::Debug for DeclarationsEnvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for DeclarationsEnvError {}

impl From<DeclarationError> for DeclarationsEnvError {
    fn from(error: DeclarationError) -> Self {
        Self {
            detail: error.to_string(),
        }
    }
}

/// The declarations `MAOS_OUTBOUND_PRIVATE` carries, read once per boot: nothing declared when the
/// variable is unset. Under `maos serve` the Host file key has been placed in the variable by then,
/// so a set variable wins over the key.
///
/// # Errors
/// A set value that is empty, is not UTF-8, or holds a refused element.
pub fn declarations_from_env() -> Result<Declarations, DeclarationsEnvError> {
    declarations_from_var(std::env::var_os(DECLARATIONS_ENV))
}

/// [`declarations_from_env`] over an explicit value (`None` = unset).
///
/// # Errors
/// As [`declarations_from_env`].
pub fn declarations_from_var(
    value: Option<OsString>,
) -> Result<Declarations, DeclarationsEnvError> {
    let Some(value) = value else {
        return Ok(Declarations::default());
    };
    let text = value.to_str().ok_or_else(|| DeclarationsEnvError {
        detail: "the value is not UTF-8".to_owned(),
    })?;
    Ok(Declarations::parse(text)?)
}

/// The `cohort` class's dial policy: strict, widened only by the operator's
/// `cohort=tls://addr:port` declarations (Story 35.3).
#[cfg(feature = "network")]
#[must_use]
pub fn cohort_policy(declarations: &Declarations) -> maos_domain::outbound::StreamPolicy {
    maos_a2a_tcp::cohort_outbound(
        maos_domain::outbound::OutboundPolicy::strict(),
        declarations.for_class(OutboundClass::Cohort),
    )
}

/// The `postgres` class's policy for the collective store's pool (Story 35.3): strict, widened
/// only by the operator's `postgres=tcp://host:port` declarations, names resolved by the Host's
/// bounded resolver.
#[must_use]
pub fn postgres_policy(declarations: &Declarations) -> maos_domain::outbound::StreamPolicy {
    maos_domain::outbound::StreamPolicy::new(
        maos_domain::outbound::Allowance::new(
            maos_domain::outbound::OutboundPolicy::strict(),
            declarations.for_class(OutboundClass::Postgres),
        ),
        std::sync::Arc::new(crate::bounded_resolver::system()),
    )
}

/// Whether the operator declared Ollama's default endpoint in class `provider`.
#[must_use]
pub fn ollama_default_declared(declarations: &Declarations) -> bool {
    maos_domain::outbound_declaration::Endpoint::parse(OLLAMA_DEFAULT)
        .is_ok_and(|endpoint| declarations.declares(OutboundClass::Provider, &endpoint))
}

/// The intent of the Host-level boot row `write_provider_endpoint_undeclared` writes. Like
/// `crypto.provider.selected` it is infrastructure about the Host, never Spirit history.
pub const PROVIDER_ENDPOINT_UNDECLARED_INTENT: &str =
    "provider.ollama:provider_endpoint_undeclared";

/// The boot row of D-35.2-06: the default Ollama endpoint is not declared, so the driver is not
/// registered and no request to it is made. One transparency-log row (ids and the fix only) and
/// one stderr line naming the declaration that registers it.
pub fn write_provider_endpoint_undeclared(
    log: &maos_kernel_core::iac::TransparencyLogAdapter,
    endpoint: &str,
) {
    let declaration = format!("provider={endpoint}");
    let payload = serde_json::json!({
        "provider": "ollama",
        "endpoint": endpoint,
        "declare": declaration,
        "switch": "outbound_private",
    });
    let _ = log.insert_frame_event(
        maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent,
        0,
        None,
        PROVIDER_ENDPOINT_UNDECLARED_INTENT,
        payload.to_string().as_bytes(),
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
    eprintln!(
        "maos: provider_endpoint_undeclared: the Ollama endpoint {endpoint} is not declared, so \
         the Ollama provider is not registered; add \"{declaration}\" to outbound_private \
         ({DECLARATIONS_ENV}) to register it"
    );
}

/// The inner adapter a class's port is built on: a recipe the factory builds, never an instance a
/// caller passes in.
#[cfg(feature = "network")]
#[derive(Clone)]
pub enum Inner {
    /// The kernel's I/O adapter (10 MiB responses).
    Kernel,
    /// The bounded `TimedHttp` adapter with these timeouts (64 KiB responses, the receipt rule).
    TimedHttp(maos_secrets::timed_http::Timeouts),
    /// `TimedHttp` for OAuth exchanges (`TimedHttp::for_oauth`): an absolute deadline even for
    /// literal addresses, which the outbound policy need not bind.
    TimedHttpOAuth(maos_secrets::timed_http::Timeouts),
    /// One call's view of `TimedHttp::for_oauth` (`TimedHttp::scoped`): every exchange ends by the
    /// scope's wall, registers its socket with the scope and reads at most `max_response` bytes.
    TimedHttpScoped {
        timeouts: maos_secrets::timed_http::Timeouts,
        scope: maos_domain::ports::mcp::CallScope,
        max_response: usize,
        channel: maos_domain::ports::mcp::Channel,
    },
}

/// The one place an inner HTTP adapter is built and wrapped in the outbound policy: `flags` is
/// what an existing per-endpoint flag admits for the whole class (strict when none applies), and
/// the declarations of `class` add their exact endpoints on top (neither narrows the other).
#[cfg(feature = "network")]
#[must_use]
pub fn for_class(
    class: OutboundClass,
    declarations: &Declarations,
    resolver: impl maos_domain::outbound::ResolveHost + 'static,
    flags: maos_domain::outbound::OutboundPolicy,
    inner: Inner,
) -> maos_domain::outbound::PolicedPort {
    use maos_domain::outbound::{Allowance, PolicedIo, PolicedPort};
    let allowance = Allowance::new(flags, declarations.for_class(class));
    // Both adapters declare that they never follow a redirect, the only way `PolicedIo::new`
    // refuses an inner port.
    match inner {
        Inner::Kernel => PolicedPort::new(
            PolicedIo::new(
                maos_kernel_core::api::IoSubsystemAdapter::new(),
                resolver,
                allowance,
            )
            .expect("the kernel adapter never follows a redirect"),
        ),
        Inner::TimedHttp(timeouts) => PolicedPort::new(
            PolicedIo::new(
                maos_secrets::timed_http::TimedHttp::new(timeouts),
                resolver,
                allowance,
            )
            .expect("TimedHttp never follows a redirect"),
        ),
        Inner::TimedHttpOAuth(timeouts) => PolicedPort::new(
            PolicedIo::new(
                maos_secrets::timed_http::TimedHttp::for_oauth(timeouts),
                resolver,
                allowance,
            )
            .expect("TimedHttp never follows a redirect"),
        ),
        Inner::TimedHttpScoped {
            timeouts,
            scope,
            max_response,
            channel,
        } => PolicedPort::new(
            PolicedIo::new(
                maos_secrets::timed_http::TimedHttp::for_oauth(timeouts).scoped(
                    scope,
                    max_response,
                    channel,
                ),
                resolver,
                allowance,
            )
            .expect("a scoped TimedHttp never follows a redirect"),
        ),
    }
}

/// The Host's registry port (class `registry`): the registry's own adapter, `RegistryHttp`, behind
/// the outbound policy. It is the third inner adapter of the factory (D-35.2-02 A): it keeps its
/// operator CA, its 64 MiB response bound and the signed, nonce-bound reply, and connects only to
/// the addresses the policy vetted (`bind`). A fallible recipe (the adapter refuses an unbound
/// https URI, a missing key or plain http without the development opt-in), so it is its own
/// function instead of an [`Inner`] variant of the infallible [`for_class`].
///
/// `RegistryClientConfig::security.development_http` is the registry's one existing flag: it
/// admits plain http to a literal loopback address and nothing more. Without it a private or
/// loopback registry answer needs a `registry=` declaration.
///
/// # Errors
/// The adapter's refusal of the URI or security configuration.
#[cfg(feature = "network")]
pub fn registry_port(
    declarations: &Declarations,
    uri: &str,
    security: &maos_registry::security::RegistrySecurityConfig,
    resolver: impl maos_domain::outbound::ResolveHost + 'static,
) -> Result<maos_domain::outbound::PolicedPort, maos_domain::ports::io_subsystem::IoError> {
    use maos_domain::outbound::{Allowance, PolicedIo, PolicedPort};
    let inner = maos_registry::http::RegistryHttp::new(uri, security.clone())?;
    let flags = registry_flags(security.development_http);
    let allowance = Allowance::new(flags, declarations.for_class(OutboundClass::Registry));
    let policed =
        PolicedIo::new(inner, resolver, allowance).expect("RegistryHttp never follows a redirect");
    Ok(PolicedPort::new(policed))
}

/// What an "allow private" flag admits for an HTTP class: private ranges and loopback answers, and
/// plain `http` to a literal loopback address; strict without it. The one rule the KMS, OTLP, A2A
/// and static MCP builders apply, and the upgrade report judges those classes by (story 35.8,
/// D-35.8-03 A).
#[cfg(feature = "network")]
#[must_use]
pub fn flag_policy(allow_private: bool) -> maos_domain::outbound::OutboundPolicy {
    if allow_private {
        maos_domain::outbound::OutboundPolicy::strict()
            .allow_loopback_http()
            .allow_private()
    } else {
        maos_domain::outbound::OutboundPolicy::strict()
    }
}

/// The registry's base policy: `development_http` admits plain `http` to a literal loopback
/// address and nothing more.
#[cfg(feature = "network")]
#[must_use]
pub fn registry_flags(development_http: bool) -> maos_domain::outbound::OutboundPolicy {
    if development_http {
        maos_domain::outbound::OutboundPolicy::strict().allow_loopback_http()
    } else {
        maos_domain::outbound::OutboundPolicy::strict()
    }
}

/// `MAOS_KMS_ALLOW_PRIVATE` and `MAOS_SIEM_ALLOW_PRIVATE`: `1` or `true` (any case), after trimming.
#[must_use]
pub fn allow_private_flag(value: &str) -> bool {
    let value = value.trim();
    value == "1" || value.eq_ignore_ascii_case("true")
}

/// `MAOS_OTLP_ALLOW_PRIVATE`: exactly `1`. The rule the OTLP wiring applies at boot, kept here so
/// the upgrade report applies the same one (story 35.8, D-35.8-03 A).
#[must_use]
pub fn otlp_allow_private(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|flag| flag == "1")
}

/// What the Host reads to build a class's allowance and resolver: the effective settings, the
/// operator's declarations, the `[host.a2a] outbound_allow_private` flag and the registry's
/// `development_http`. Story 35.8's upgrade report judges every configured endpoint by it
/// (D-35.8-03 A, D-35.8-04 A).
#[cfg(feature = "network")]
pub struct Judge<'a> {
    pub settings: &'a crate::effective_settings::EffectiveSettings,
    pub declarations: &'a Declarations,
    pub a2a_allow_private: bool,
    pub registry_development_http: bool,
    /// Replaces every class's own resolver when set: for tests, so no name is looked up.
    pub resolver: Option<std::sync::Arc<dyn maos_domain::outbound::ResolveHost>>,
}

/// One MCP endpoint and the server that names it.
#[cfg(feature = "network")]
#[derive(Debug, Clone)]
pub struct McpEndpoint {
    pub server: maos_domain::ports::McpServer,
    pub endpoint: String,
    /// The server's OAuth issuer rather than its resource URI.
    pub oauth_issuer: bool,
}

/// Why an MCP endpoint is refused: its server's configuration (boot's own code and setting) or
/// the endpoint itself.
#[cfg(feature = "network")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpRefusal {
    Server(crate::mcp_oauth::PolicyRefusal),
    Endpoint(maos_domain::outbound::OutboundRefusal),
}

#[cfg(feature = "network")]
impl Judge<'_> {
    /// The base flags boot builds for `class`'s endpoint `endpoint`: the class's per-endpoint flag
    /// (KMS, OTLP, SIEM, A2A, the MCP server that names the endpoint, the registry), else strict.
    #[must_use]
    pub fn flags(
        &self,
        class: OutboundClass,
        endpoint: &str,
    ) -> maos_domain::outbound::OutboundPolicy {
        use maos_domain::outbound::OutboundPolicy;
        let set = |name: &str| self.settings.get(name).is_some_and(allow_private_flag);
        match class {
            OutboundClass::Kms => flag_policy(set("MAOS_KMS_ALLOW_PRIVATE")),
            OutboundClass::Otlp => flag_policy(otlp_allow_private(
                self.settings
                    .get("MAOS_OTLP_ALLOW_PRIVATE")
                    .map(std::ffi::OsStr::new),
            )),
            OutboundClass::Siem if set("MAOS_SIEM_ALLOW_PRIVATE") => {
                OutboundPolicy::strict().allow_private()
            }
            OutboundClass::A2a => flag_policy(self.a2a_allow_private),
            OutboundClass::Registry => registry_flags(self.registry_development_http),
            OutboundClass::Mcp => self.mcp_flags(endpoint),
            _ => OutboundPolicy::strict(),
        }
    }

    /// Every MCP endpoint the settings name, one row per server and field (`MAOS_MCP_<S>_URI`,
    /// `MAOS_MCP_<S>_OAUTH_ISSUER`), so two servers that share a URL stay two rows.
    #[must_use]
    pub fn mcp_endpoints(&self) -> Vec<McpEndpoint> {
        use maos_domain::ports::McpServer;
        let mut rows = Vec::new();
        for server in [
            McpServer::Calendar,
            McpServer::Slack,
            McpServer::Linear,
            McpServer::Figma,
            McpServer::Web,
            McpServer::Arxiv,
            McpServer::Github,
            McpServer::CitationGraph,
        ] {
            let stem = server.env_stem();
            for (suffix, oauth_issuer) in [("URI", false), ("OAUTH_ISSUER", true)] {
                if let Some(endpoint) = self
                    .settings
                    .get(&format!("MAOS_MCP_{stem}_{suffix}"))
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    rows.push(McpEndpoint {
                        server,
                        endpoint: endpoint.to_owned(),
                        oauth_issuer,
                    });
                }
            }
        }
        rows
    }

    /// The policy of one MCP server's endpoint, through the function boot builds that server's
    /// policy with. A server whose configuration boot refuses is the refusal itself
    /// ([`McpRefusal::Server`], boot's own code and setting), never a stricter policy in its
    /// place; the refusal of the URI is the endpoint's to report, so its policy is the flag the
    /// server's own settings give.
    fn mcp_policy_of(
        &self,
        row: &McpEndpoint,
    ) -> Result<maos_domain::outbound::OutboundPolicy, crate::mcp_oauth::PolicyRefusal> {
        use crate::mcp_oauth::{server_policy, EnvReader, SecretEnv, STATIC_URI_REFUSED};
        let read = |name: &str| self.settings.get(name).map(std::ffi::OsString::from);
        let uri_setting = self
            .settings
            .get(&format!("MAOS_MCP_{}_URI", row.server.env_stem()));
        let uri = uri_setting.map_or(row.endpoint.as_str(), str::trim);
        let env = || EnvReader {
            read: &read,
            // The client secret is not read here: a server without one is refused at boot
            // for that reason, which is not an endpoint question.
            secret: SecretEnv::Absent,
        };
        match server_policy(row.server, uri, env(), self.declarations) {
            Ok(policy) if row.oauth_issuer => Ok(policy.oauth.unwrap_or(policy.resource)),
            Ok(policy) => Ok(policy.resource),
            Err(refusal) if refusal.code == STATIC_URI_REFUSED => {
                crate::mcp_oauth::static_allow_private(&env(), row.server).map(flag_policy)
            }
            // Boot reads a server's policy only when its URI is set.
            Err(_) if uri_setting.map_or(true, |value| value.trim().is_empty()) => {
                Ok(maos_domain::outbound::OutboundPolicy::strict())
            }
            Err(refusal) => Err(refusal),
        }
    }

    /// The flags of the first MCP server that names `endpoint` (strict when none does).
    fn mcp_flags(&self, endpoint: &str) -> maos_domain::outbound::OutboundPolicy {
        self.mcp_endpoints()
            .iter()
            .find(|row| row.endpoint == endpoint)
            .and_then(|row| self.mcp_policy_of(row).ok())
            .unwrap_or_else(maos_domain::outbound::OutboundPolicy::strict)
    }

    /// Judge one MCP endpoint by its own server's policy.
    ///
    /// # Errors
    /// The refusal of the server's configuration boot gives, or the refusal the endpoint would
    /// meet.
    pub fn vet_mcp(&self, row: &McpEndpoint) -> Result<(), McpRefusal> {
        let flags = self.mcp_policy_of(row).map_err(McpRefusal::Server)?;
        maos_domain::outbound::Allowance::new(
            flags,
            self.declarations.for_class(OutboundClass::Mcp),
        )
        .vet_url(
            &row.endpoint,
            self.resolver_for(OutboundClass::Mcp).as_ref(),
        )
        .map(|_| ())
        .map_err(McpRefusal::Endpoint)
    }

    /// The resolver `class` resolves names with at boot or first use.
    fn resolver_for(
        &self,
        class: OutboundClass,
    ) -> std::sync::Arc<dyn maos_domain::outbound::ResolveHost> {
        if let Some(resolver) = &self.resolver {
            return std::sync::Arc::clone(resolver);
        }
        match class {
            OutboundClass::Registry => std::sync::Arc::new(maos_registry::http::RegistryResolver),
            _ => std::sync::Arc::new(crate::bounded_resolver::system()),
        }
    }

    /// Judge `endpoint` of `class` the way boot or first use does: the class's flags plus its
    /// declarations, names resolved by the class's own resolver.
    ///
    /// # Errors
    /// The refusal the endpoint would meet.
    pub fn vet(
        &self,
        class: OutboundClass,
        endpoint: &str,
    ) -> Result<(), maos_domain::outbound::OutboundRefusal> {
        use maos_domain::outbound::{Allowance, OutboundRefusal, StreamPolicy};
        use maos_domain::outbound_declaration::Scheme;
        let stream = match class {
            OutboundClass::Siem => Some(Scheme::Tls),
            OutboundClass::Cohort => Some(Scheme::Tls),
            OutboundClass::Postgres => Some(Scheme::Tcp),
            OutboundClass::WorkerEgress => Some(Scheme::Https),
            _ => None,
        };
        let Some(scheme) = stream else {
            return Allowance::new(
                self.flags(class, endpoint),
                self.declarations.for_class(class),
            )
            .vet_url(endpoint, self.resolver_for(class).as_ref())
            .map(|_| ());
        };
        // A cohort peer is dialed by the transport's own parser (`tls://<ip>:<port>`, a literal
        // socket address); what it rejects is refused here too.
        let (host, port) = if class == OutboundClass::Cohort {
            let addr = maos_a2a_tcp::peer_endpoint_addr(endpoint)
                .map_err(|_| OutboundRefusal::UrlInvalid)?;
            (addr.ip().to_string(), addr.port())
        } else {
            split_stream_endpoint(endpoint).ok_or(OutboundRefusal::UrlInvalid)?
        };
        // The stream classes boot builds through their own policy functions (strict, or the SIEM
        // flag, plus the class's declarations); only the resolver is replaced when one is injected.
        let policy: StreamPolicy = match class {
            OutboundClass::Cohort => cohort_policy(self.declarations),
            OutboundClass::Postgres => postgres_policy(self.declarations),
            OutboundClass::WorkerEgress => worker_policy(self.declarations),
            _ => StreamPolicy::new(
                Allowance::new(
                    self.flags(class, endpoint),
                    self.declarations.for_class(class),
                ),
                self.resolver_for(class),
            ),
        };
        let policy = match &self.resolver {
            Some(resolver) => {
                StreamPolicy::new(policy.allowance().clone(), std::sync::Arc::clone(resolver))
            }
            None => policy,
        };
        // The endpoint text of a Worker grant names `http` for a literal loopback address and
        // `https` otherwise; the declaration scheme is the one the proxy uses (D-35.3-03 A).
        let scheme = if class == OutboundClass::WorkerEgress {
            if endpoint.starts_with("http://") {
                Scheme::Http
            } else {
                Scheme::Https
            }
        } else {
            scheme
        };
        policy.vet(scheme, &host, port).map(|_| ())
    }
}

#[cfg(all(feature = "network", unix))]
fn worker_policy(declarations: &Declarations) -> maos_domain::outbound::StreamPolicy {
    crate::egress::worker_outbound(declarations)
}

#[cfg(all(feature = "network", not(unix)))]
fn worker_policy(declarations: &Declarations) -> maos_domain::outbound::StreamPolicy {
    postgres_policy(declarations)
}

/// Host and port of a `<scheme>://host:port` stream endpoint (an IPv6 literal keeps no brackets).
#[cfg(feature = "network")]
fn split_stream_endpoint(endpoint: &str) -> Option<(String, u16)> {
    let (_, rest) = endpoint.split_once("://")?;
    let (host, port) = rest.rsplit_once(':')?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    Some((host.to_owned(), port.parse().ok()?))
}

/// Everything the Host is configured to reach, one `(class, endpoint)` per configured endpoint, in
/// a stable order; a class with nothing configured contributes none. Story 8's upgrade report reads
/// this and tells the operator which private ones need a declaration.
///
/// The hosted vendors are always configured at their fixed endpoints; Ollama contributes its
/// endpoint (`MAOS_OLLAMA_URL`, else the default) unless it is switched off (empty or `skip`).
/// A2A peers come from the Host file's `[[host.a2a.outbound]]` table and the registry from the
/// resolved operator configuration, neither of which has an environment name.
///
/// Raw-stream endpoints (Story 35.3, D-35.3-09 B): the SIEM collector (`MAOS_SIEM_ENDPOINT`, as
/// `tls://host:port`), the collective store's TCP host (`MAOS_LOOM_POSTGRES`, as
/// `tcp://host:port`; a Unix-socket host is not an outbound endpoint), every cohort peer the
/// `MAOS_COHORT_DAEMON_CONFIG` file names (its `tls://` endpoint), and each of `worker_grants`
/// that is a literal loopback or private address (a granted name is not classifiable without
/// resolving it; its answer is vetted when a request is made).
///
/// Story 35.8 (D-35.8-06 A): every granted destination is listed, names and public literals
/// included, so the upgrade report classifies each by resolving it with the Worker resolver.
/// The Ollama default is not listed unless declared (D-35.8-01 B): the report adds the
/// code-default finding with boot's own rule ([`ollama_default_declared`]).
#[cfg(feature = "network")]
#[cfg_attr(not(feature = "online-adapters"), allow(unused_variables))]
#[must_use]
pub fn configured_endpoints(
    settings: &crate::effective_settings::EffectiveSettings,
    host: Option<&crate::host_config::HostConfig>,
    registry_uri: Option<&str>,
    worker_grants: &[maos_domain::host_grant::EgressDestination],
) -> Vec<(OutboundClass, String)> {
    let mut found: Vec<(OutboundClass, String)> = [
        ANTHROPIC_ENDPOINT,
        OPENAI_ENDPOINT,
        GEMINI_ENDPOINT,
        KIMI_ENDPOINT,
    ]
    .into_iter()
    .map(|endpoint| (OutboundClass::Provider, endpoint.to_owned()))
    .collect();
    // Ollama is listed only when its driver is registered (`main.rs`): an explicit URL, or the
    // default once `provider=http://127.0.0.1:11434` is declared. The declarations are the
    // effective `MAOS_OUTBOUND_PRIVATE` (a bad value refuses the boot, so none here).
    let declarations =
        declarations_from_var(settings.get(DECLARATIONS_ENV).map(std::ffi::OsString::from))
            .unwrap_or_default();
    match settings.get("MAOS_OLLAMA_URL").map(str::trim) {
        None if ollama_default_declared(&declarations) => {
            found.push((OutboundClass::Provider, OLLAMA_DEFAULT.to_owned()));
        }
        None => {}
        Some("" | "skip") => {}
        Some(url) => found.push((OutboundClass::Provider, url.to_owned())),
    }
    if let Some(uri) =
        registry_uri.filter(|uri| uri.starts_with("http://") || uri.starts_with("https://"))
    {
        found.push((OutboundClass::Registry, uri.to_owned()));
    }
    for stem in [
        "CALENDAR",
        "SLACK",
        "LINEAR",
        "FIGMA",
        "WEB",
        "ARXIV",
        "GITHUB",
        "CITATION_GRAPH",
    ] {
        if let Some(uri) = non_empty(settings, &format!("MAOS_MCP_{stem}_URI")) {
            found.push((OutboundClass::Mcp, uri.to_owned()));
        }
        // The OAuth authorization server of a server is class `mcp` too (D-35.2-01 A).
        if let Some(issuer) = non_empty(settings, &format!("MAOS_MCP_{stem}_OAUTH_ISSUER")) {
            found.push((OutboundClass::Mcp, issuer.to_owned()));
        }
    }
    for (class, name) in [
        (OutboundClass::Kms, "MAOS_KMS_ENDPOINT"),
        (OutboundClass::Otlp, "MAOS_OTLP_ENDPOINT"),
        (OutboundClass::Oidc, "MAOS_SSO_DISCOVERY_ISSUER"),
    ] {
        if let Some(value) = non_empty(settings, name) {
            found.push((class, value.to_owned()));
        }
    }
    if let Some(raw) = non_empty(settings, "MAOS_SIEM_ENDPOINT") {
        found.push((
            OutboundClass::Siem,
            siem_endpoint(raw).unwrap_or_else(|| UNPARSABLE_ENDPOINT.to_owned()),
        ));
    }
    if let Some(raw) = non_empty(settings, "MAOS_LOOM_POSTGRES") {
        // A Unix-socket host is not an outbound endpoint; a string the parser refuses is a setting
        // boot cannot use, which the report must show.
        match postgres_endpoint(raw) {
            Ok(Some(endpoint)) => found.push((OutboundClass::Postgres, endpoint)),
            Ok(None) => {}
            Err(()) => found.push((OutboundClass::Postgres, UNPARSABLE_ENDPOINT.to_owned())),
        }
    }
    if let Some(path) = non_empty(settings, "MAOS_COHORT_DAEMON_CONFIG") {
        found.extend(
            cohort_peer_endpoints(path)
                .into_iter()
                .map(|endpoint| (OutboundClass::Cohort, endpoint)),
        );
    }
    // The endpoint text is a `worker_egress` declaration's right-hand side: the scheme the proxy
    // will use for the destination (`http` for a literal loopback IPv4, `https` otherwise;
    // D-35.3-03 A), host and port.
    found.extend(worker_grants.iter().map(|grant| {
        let loopback = grant.host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| {
            maos_domain::outbound::classify_ip(ip.into())
                == maos_domain::outbound::IpClass::Loopback
        });
        let scheme = if loopback { "http" } else { "https" };
        (OutboundClass::WorkerEgress, format!("{scheme}://{grant}"))
    }));
    #[cfg(feature = "online-adapters")]
    if let Some(a2a) = host.and_then(crate::host_config::HostConfig::a2a) {
        found.extend(
            a2a.outbound_card_urls()
                .map(|url| (OutboundClass::A2a, url.to_owned())),
        );
        // The listener's bearer-peer OIDC discovery (no static JWKS) is an outbound fetch too.
        found.extend(
            a2a.discovery_issuers()
                .into_iter()
                .map(|issuer| (OutboundClass::Oidc, issuer.to_owned())),
        );
    }
    found
}

/// `tls://host:port` for a `MAOS_SIEM_ENDPOINT` value, parsed by the function boot reads the
/// setting with; `None` when boot refuses it.
#[cfg(feature = "network")]
fn siem_endpoint(raw: &str) -> Option<String> {
    use maos_domain::outbound_declaration::{Endpoint, Scheme};
    let (host, port) = crate::enterprise_identity::parse_siem_endpoint(raw).ok()?;
    Endpoint::of_host_port(Scheme::Tls, &host, port).map(|endpoint| endpoint.to_string())
}

/// What [`configured_endpoints`] lists for a setting that is set but that boot cannot read as an
/// endpoint (never the setting's text: a connection string may carry a credential). Every class
/// judges it `outbound_url_invalid`.
pub const UNPARSABLE_ENDPOINT: &str = "(unparsable)";

/// `tcp://host:port` for a TCP collective-store host; `Ok(None)` for a Unix socket; `Err` for a
/// connection string the store's own parser (`backend_identity`) refuses.
#[cfg(feature = "network")]
fn postgres_endpoint(connection: &str) -> Result<Option<String>, ()> {
    use maos_domain::outbound_declaration::{Endpoint, Scheme};
    let (host, port, _) = maos_loom_lite::store::backend_identity(connection).map_err(|_| ())?;
    if host.starts_with('/') {
        return Ok(None);
    }
    Endpoint::of_host_port(Scheme::Tcp, &host, port)
        .map(|endpoint| Some(endpoint.to_string()))
        .ok_or(())
}

/// The `endpoint` of every `[[peers]]` table of the cohort daemon config at `path`; nothing when
/// the file cannot be read or parsed (the upgrade report reports that file itself, through
/// [`cohort_config`]).
#[cfg(feature = "network")]
fn cohort_peer_endpoints(path: impl AsRef<std::path::Path>) -> Vec<String> {
    cohort_config(path)
        .map(|(peers, _)| peers)
        .unwrap_or_default()
}

/// The cohort daemon config at `path`: its `[[peers]]` endpoints and its `worker_manifest` path
/// (a relative path is the daemon's working directory's, as the daemon reads it).
///
/// # Errors
/// A fixed reason: the file cannot be read, or is not TOML.
#[cfg(feature = "network")]
pub fn cohort_config(
    path: impl AsRef<std::path::Path>,
) -> Result<(Vec<String>, Option<std::path::PathBuf>), &'static str> {
    let text = std::fs::read_to_string(path).map_err(|_| "the file cannot be read")?;
    let value = toml::from_str::<toml::Value>(&text).map_err(|_| "the file does not parse")?;
    let peers = value
        .get("peers")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|peer| peer.get("endpoint").and_then(toml::Value::as_str))
        .map(str::to_owned)
        .collect();
    let worker_manifest = value
        .get("worker_manifest")
        .and_then(toml::Value::as_str)
        .map(std::path::PathBuf::from);
    Ok((peers, worker_manifest))
}

/// The environment (`MAOS_OUTBOUND_PRIVATE`, or nothing) that declares, in class `cohort`, every
/// peer endpoint the cohort daemon config at `config` names. See [`declaration_env`].
#[cfg(feature = "network")]
#[must_use]
pub fn cohort_declaration_env(config: impl AsRef<std::path::Path>) -> Vec<(&'static str, String)> {
    declaration_env(Some(config.as_ref()), None)
}

/// The environment (`MAOS_OUTBOUND_PRIVATE`, or nothing) that declares every endpoint a fixture
/// Host reaches over loopback: each `tls://` peer of the cohort daemon config at `cohort_config`
/// (class `cohort`) and the TCP host of the collective store connection string `postgres` (class
/// `postgres`). For tests that run real processes against local fixtures, and the declarations an
/// installer writes for a cohort (E44).
#[cfg(feature = "network")]
#[must_use]
pub fn declaration_env(
    cohort_config: Option<&std::path::Path>,
    postgres: Option<&str>,
) -> Vec<(&'static str, String)> {
    let mut declared: Vec<String> = cohort_config
        .map(cohort_peer_endpoints)
        .unwrap_or_default()
        .into_iter()
        .filter(|endpoint| endpoint.starts_with("tls://"))
        .map(|endpoint| format!("cohort={endpoint}"))
        .collect();
    declared.extend(
        postgres
            .and_then(|connection| postgres_endpoint(connection).ok().flatten())
            .map(|endpoint| format!("postgres={endpoint}")),
    );
    if declared.is_empty() {
        Vec::new()
    } else {
        vec![(DECLARATIONS_ENV, declared.join(","))]
    }
}

#[cfg(feature = "network")]
fn non_empty<'a>(
    settings: &'a crate::effective_settings::EffectiveSettings,
    name: &str,
) -> Option<&'a str> {
    settings.get(name).map(str::trim).filter(|v| !v.is_empty())
}

/// `(scheme, host, port)` of a `<scheme>://[userinfo@]host[:port][/...]` endpoint; a missing port
/// is the scheme's default (`http` 80, `https` 443). `None` for anything else.
///
/// Read the way a URL parser reads it, so what is shown is what is dialled: ASCII tab and newline
/// are dropped, `\` ends the authority as `/` does, and a host or port with any character a
/// host name or address cannot carry (anything unparsable) gives `None`, never a partial value.
pub fn split_endpoint(endpoint: &str) -> Option<(String, String, u16)> {
    let cleaned: String = endpoint
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let (scheme, rest) = cleaned.trim_matches(|c: char| c <= ' ').split_once("://")?;
    let authority = rest.split(['/', '\\', '?', '#']).next()?;
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let (host, port) = match authority.strip_prefix('[') {
        Some(inner) => {
            let (host, after) = inner.split_once(']')?;
            (host, after.strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') => (host, Some(port)),
            _ => (authority, None),
        },
    };
    let scheme = scheme.to_ascii_lowercase();
    let port = match port {
        Some(port) => port.parse().ok()?,
        None => match scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => return None,
        },
    };
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    host_ok.then(|| (scheme, host.to_owned(), port))
}

/// An endpoint for display: scheme, host and port only, never userinfo, path or query.
pub fn shown_endpoint(endpoint: &str) -> String {
    match split_endpoint(endpoint) {
        Some((scheme, host, port)) if host.contains(':') => format!("{scheme}://[{host}]:{port}"),
        Some((scheme, host, port)) => format!("{scheme}://{host}:{port}"),
        None => "(an endpoint that does not parse)".to_owned(),
    }
}

/// The `outbound_private` element admitting exactly `endpoint` in `class`, when a declaration can
/// admit it: the grammar takes `https`, and `http` only to a literal loopback address.
pub fn declaration_for(class: OutboundClass, endpoint: &str) -> Option<String> {
    let (scheme, host, port) = split_endpoint(endpoint)?;
    let scheme = class
        .schemes()
        .iter()
        .copied()
        .find(|candidate| candidate.as_str() == scheme)?;
    let text =
        maos_domain::outbound_declaration::Endpoint::of_host_port(scheme, &host, port)?.to_string();
    maos_domain::outbound_declaration::Endpoint::parse_for(class, &text)
        .ok()
        .map(|_| format!("{}={text}", class.as_str()))
}

/// The refusal of `endpoint` in `class` as a boot refusal says it: the stable code, the endpoint
/// (scheme, host and port only, never userinfo, path or query) and what `outbound_private` can do
/// about it, the exact element when a declaration admits this endpoint.
#[must_use]
pub fn refusal_text(
    class: OutboundClass,
    endpoint: &str,
    refusal: maos_domain::outbound::OutboundRefusal,
) -> String {
    use maos_domain::outbound::OutboundRefusal::{Http, Loopback, Private};
    let code = refusal.code();
    let shown = shown_endpoint(endpoint);
    let hint = match refusal {
        Http | Loopback | Private => match declaration_for(class, endpoint) {
            Some(element) => format!(
                "add {element} to outbound_private ({DECLARATIONS_ENV}) to admit exactly this \
                 endpoint"
            ),
            None => format!(
                "outbound_private ({DECLARATIONS_ENV}) cannot admit it (plain http is admitted \
                 only to a literal loopback address): use https, or a literal loopback address"
            ),
        },
        _ => format!(
            "no outbound_private ({DECLARATIONS_ENV}) declaration clears this refusal: point \
             the {class} endpoint at another endpoint"
        ),
    };
    format!("{code}: {shown}; {hint}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_declares_nothing_and_set_empty_or_bad_is_refused_naming_the_variable() {
        assert!(declarations_from_var(None).expect("unset").is_empty());
        for bad in [
            "",
            "provider=http://localhost:11434",
            "nope=https://a.example:1",
        ] {
            let error = declarations_from_var(Some(bad.into())).expect_err(bad);
            assert!(error.to_string().starts_with(DECLARATIONS_ENV), "{error}");
            assert!(!error.to_string().contains("a.example"), "{error}");
        }
        let set = declarations_from_var(Some("kms=https://kms.example:443".into())).unwrap();
        assert_eq!(set.for_class(OutboundClass::Kms).len(), 1);
    }

    #[test]
    fn a_declaration_admits_https_and_a_loopback_literal_but_never_a_name_over_http() {
        assert_eq!(
            declaration_for(OutboundClass::Provider, "http://127.0.0.1:11434").as_deref(),
            Some("provider=http://127.0.0.1:11434")
        );
        assert_eq!(
            declaration_for(OutboundClass::Mcp, "https://mcp.corp.example:8443/x?y=1").as_deref(),
            Some("mcp=https://mcp.corp.example:8443")
        );
        assert_eq!(
            declaration_for(OutboundClass::Cohort, "tls://10.0.0.5:9443").as_deref(),
            Some("cohort=tls://10.0.0.5:9443")
        );
        assert_eq!(
            declaration_for(OutboundClass::Provider, "http://localhost:11434"),
            None
        );
        assert_eq!(
            declaration_for(OutboundClass::Provider, "http://10.0.0.7:11434"),
            None
        );
    }

    #[test]
    fn an_endpoint_is_shown_as_the_url_parser_reads_it_and_nothing_else() {
        for (raw, shown) in [
            ("https://127.0.0.1\\secret", "https://127.0.0.1:443"),
            ("https://h.example\\secret:99", "https://h.example:443"),
            ("http://h.example:8080\\x@y", "http://h.example:8080"),
            ("https://u:p@h.example/x", "https://h.example:443"),
            ("https://h.example?token=x", "https://h.example:443"),
            ("https://h.example#frag", "https://h.example:443"),
            ("  https://h.example:9/p \n", "https://h.example:9"),
            ("https://h.exa\tmple/p", "https://h.example:443"),
            ("https://[::1]:8200/p", "https://[::1]:8200"),
        ] {
            assert_eq!(shown_endpoint(raw), shown, "{raw:?}");
        }
        // Unparsable: nothing of the input is shown.
        for raw in [
            "https://h.exa mple/secret",
            "https://h.example:port/secret",
            "https://us%65r@h%2eexample/secret",
            "secret-text",
            "https://",
        ] {
            let text = shown_endpoint(raw);
            assert_eq!(text, "(an endpoint that does not parse)", "{raw:?}");
        }
    }

    #[test]
    fn an_endpoint_is_shown_without_userinfo_path_or_query() {
        assert_eq!(
            shown_endpoint("https://user:secret@kms.example/v1?token=x"),
            "https://kms.example:443"
        );
    }

    #[test]
    fn a_refusal_text_names_the_endpoint_and_the_declaration_never_a_credential() {
        use maos_domain::outbound::OutboundRefusal;
        let text = refusal_text(
            OutboundClass::Kms,
            "https://user:secret@127.0.0.1:8200/v1?token=x",
            OutboundRefusal::Loopback,
        );
        assert!(
            text.starts_with("outbound_loopback_refused: https://127.0.0.1:8200;"),
            "{text}"
        );
        assert!(text.contains("kms=https://127.0.0.1:8200"), "{text}");
        assert!(text.contains("outbound_private"), "{text}");
        assert!(
            !text.contains("secret") && !text.contains("token"),
            "{text}"
        );
        let text = refusal_text(
            OutboundClass::Otlp,
            "https://169.254.169.254/x",
            OutboundRefusal::LinkLocal,
        );
        assert!(
            text.contains("169.254.169.254:443") && text.contains("outbound_private"),
            "{text}"
        );
        assert!(!text.contains("otlp="), "{text}");
    }
}
