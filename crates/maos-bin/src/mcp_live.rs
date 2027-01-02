//! Story 18-8 CR-5, Story 35.2 — one `--live` MCP server's client, built once for Butler and the
//! Researcher alike.
//!
//! In the library, not `main.rs`, so `crates/maos-bin/tests/` drives the production builder. The
//! resource port every server's client talks through is one class-`mcp` port from
//! `outbound_io::for_class`, over the server's own policy flags and the operator's declarations
//! (AD-18): the Researcher's servers are policed exactly as Butler's are.

use std::sync::Arc;

use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::mcp::{McpError, McpTransportId};
use maos_domain::ports::{McpServer, SecretKey, SecretStore, SecretStoreError};
use maos_mcp::transport::streamable_http::StreamableHttpTransport;
use maos_mcp::{McpClientImpl, McpServerEntry, McpTransport};

use crate::mcp_oauth::{
    server_policy, wire, EnvReader, PolicyRefusal, SecretEnv, ServerPolicy,
    STATIC_ALLOW_PRIVATE_INVALID, STATIC_URI_REFUSED,
};

/// The server `[host.foreign_tools]` calls `name`.
#[must_use]
pub fn server_named(name: &str) -> Option<McpServer> {
    Some(match name {
        "calendar" => McpServer::Calendar,
        "slack" => McpServer::Slack,
        "linear" => McpServer::Linear,
        "figma" => McpServer::Figma,
        "web" => McpServer::Web,
        "arxiv" => McpServer::Arxiv,
        "github" => McpServer::Github,
        "citation-graph" => McpServer::CitationGraph,
        _ => return None,
    })
}

/// The clients of `servers` (Story 38.8), each at its `MAOS_MCP_<SERVER>_URI`. A server with no address is left out:
/// its tools answer `tool_unserved`.
///
/// # Errors
/// As [`live_mcp_client`].
pub fn tool_clients(
    servers: &std::collections::BTreeSet<&str>,
    declarations: &Declarations,
    secrets: &dyn SecretStore,
    oauth_secrets: &[SecretEnv; 8],
    read_env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> Result<
    std::collections::BTreeMap<String, Arc<dyn maos_mcp::McpClient + Send + Sync>>,
    LiveMcpError,
> {
    let mut clients: std::collections::BTreeMap<
        String,
        Arc<dyn maos_mcp::McpClient + Send + Sync>,
    > = std::collections::BTreeMap::new();
    for name in servers {
        let Some(server) = server_named(name) else {
            continue;
        };
        let variable = format!("MAOS_MCP_{}_URI", name.to_uppercase().replace('-', "_"));
        let uri = read_env(&variable)
            .and_then(|uri| uri.into_string().ok())
            .unwrap_or_default();
        let wired = live_mcp_client(
            declarations,
            secrets,
            server,
            uri,
            oauth_secrets[server as usize],
            read_env,
        )?;
        if let Some((client, _policy)) = wired {
            clients.insert((*name).to_owned(), Arc::new(client));
        }
    }
    Ok(clients)
}

/// Why [`live_mcp_client`] built nothing usable: the client failed to build, or the server's
/// outbound configuration is refused (a static server's policy, `MAOS_MCP_<S>_ALLOW_PRIVATE` or
/// an `mcp` declaration; Story 35.2).
pub enum LiveMcpError {
    Build(McpError),
    Refused(PolicyRefusal),
}

impl std::fmt::Display for LiveMcpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Build(error) => write!(f, "{error}"),
            Self::Refused(refusal) => write!(f, "{refusal}"),
        }
    }
}

/// Story 18-8 CR-5 — one `--live` MCP server's client, for Butler and the
/// Researcher. The JSON-RPC server name and the bearer key both derive from
/// `server` (review TIA-4: no server is wired under another's name or
/// bearer). Review ruling D-18-8-R1: a bearer lookup error leaves only THIS
/// server unconfigured, warned with the error kind — never the value.
///
/// Story 35.2 (AD-18): the resource port is one `mcp` port from the one factory, over the server's
/// own policy flags, for the Researcher and Butler alike; the policy comes back with the client.
pub fn live_mcp_client(
    declarations: &Declarations,
    secrets: &dyn SecretStore,
    server: McpServer,
    uri: String,
    oauth_secret: SecretEnv,
    read_env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> Result<Option<(McpClientImpl, ServerPolicy)>, LiveMcpError> {
    let key = SecretKey::McpBearer(server);
    let name = key
        .as_str()
        .trim_start_matches("mcp-")
        .trim_end_matches("-bearer");
    if uri.is_empty() {
        return Ok(None);
    }
    let bearer = match secrets.get(key) {
        Ok(bearer) => bearer,
        Err(error) => {
            let kind = match error {
                SecretStoreError::Unavailable(_) => "unavailable",
                SecretStoreError::Access(_) => "access failed",
                SecretStoreError::InvalidEncoding => "invalid encoding",
            };
            eprintln!(
                "maos run: warning — the {name} MCP bearer lookup failed (secret store: {kind}); \
                 {name} is unconfigured for this run"
            );
            return Ok(None);
        }
    };
    // Story 23-1 — a server with `MAOS_MCP_<S>_OAUTH_*` set takes its token from its
    // authorization server (D-23-1-09 A: a static bearer beside it refuses the server).
    let oauth_env = EnvReader {
        read: read_env,
        secret: oauth_secret,
    };
    let policy = match server_policy(
        server,
        &uri,
        EnvReader {
            read: read_env,
            secret: oauth_secret,
        },
        declarations,
    ) {
        Ok(policy) => policy,
        // A static server's refused outbound configuration fails the boot, naming the setting.
        Err(refusal)
            if matches!(
                refusal.code,
                STATIC_ALLOW_PRIVATE_INVALID | STATIC_URI_REFUSED
            ) =>
        {
            return Err(LiveMcpError::Refused(refusal));
        }
        Err(refusal) => {
            eprintln!(
                "maos run: warning — the {name} MCP server is unconfigured for this run \
                 ({})",
                refusal.code
            );
            return Ok(None);
        }
    };
    let io = crate::outbound_io::for_class(
        OutboundClass::Mcp,
        declarations,
        crate::bounded_resolver::system(),
        policy.resource,
        crate::outbound_io::Inner::Kernel,
    );
    let transport = match wire(
        &io,
        secrets,
        server,
        &uri,
        bearer.is_some(),
        oauth_env,
        declarations,
    ) {
        Ok(Some(transport)) => transport,
        Ok(None) => StreamableHttpTransport::new(io, uri, bearer),
        Err(code) => {
            eprintln!(
                "maos run: warning — the {name} MCP server is unconfigured for this run \
                 ({code})"
            );
            return Ok(None);
        }
    };
    let entry = McpServerEntry {
        name: name.into(),
        transport: McpTransportId::StreamableHttp,
        fallback_transport: None,
    };
    McpClientImpl::new(
        std::collections::BTreeMap::from([(
            McpTransportId::StreamableHttp,
            Arc::new(transport) as Arc<dyn McpTransport>,
        )]),
        McpTransportId::StreamableHttp,
        std::collections::BTreeMap::from([(name.to_owned(), entry)]),
    )
    .map(|client| Some((client, policy)))
    .map_err(LiveMcpError::Build)
}
