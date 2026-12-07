//! Secret materialization port (Story 16-4, ADR-051 / NFR-Sec-19).
//!
//! The domain owns the closed credential names and object-safe seam. OS
//! keyrings, process-environment fallback, and encrypted files remain adapters
//! outside the kernel dependency closure.

/// Credentials MAOS may read and remove. The set is intentionally closed so
/// purge never enumerates or deletes operator-owned keyring entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKey {
    AnthropicApiKey,
    OpenAiApiKey,
    GeminiApiKey,
    KimiApiKey,
    /// Story 18-8 AC2 — the bearer MAOS sends to one MCP server.
    McpBearer(McpServer),
    /// Story 23-8 — the bearer MAOS sends to the operator's external KMS
    /// endpoint (`MAOS_KMS_ENDPOINT`).
    KmsBearer,
    /// Story 23-1 — the OAuth client secret MAOS presents at the authorization
    /// server that protects one MCP server (client-credentials grant).
    McpClientSecret(McpServer),
    /// Bearer for the operator-configured OTLP trace collector only.
    OtlpBearer,
    /// Story 23-4 — the PEM private key of the optional mTLS client certificate
    /// MAOS presents to the operator's syslog-over-TLS collector
    /// (`MAOS_SIEM_CLIENT_CERT_FILE`).
    SiemClientKey,
}

/// The eight MCP servers with a `MAOS_MCP_<SERVER>_URI` row (closed, like
/// [`SecretKey`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum McpServer {
    Calendar,
    Slack,
    Linear,
    Figma,
    Web,
    Arxiv,
    Github,
    CitationGraph,
}

impl McpServer {
    /// (`as_str`, `environment_variable`) of this server's bearer key.
    const fn bearer_names(self) -> (&'static str, &'static str) {
        match self {
            Self::Calendar => ("mcp-calendar-bearer", "MAOS_MCP_CALENDAR_BEARER"),
            Self::Slack => ("mcp-slack-bearer", "MAOS_MCP_SLACK_BEARER"),
            Self::Linear => ("mcp-linear-bearer", "MAOS_MCP_LINEAR_BEARER"),
            Self::Figma => ("mcp-figma-bearer", "MAOS_MCP_FIGMA_BEARER"),
            Self::Web => ("mcp-web-bearer", "MAOS_MCP_WEB_BEARER"),
            Self::Arxiv => ("mcp-arxiv-bearer", "MAOS_MCP_ARXIV_BEARER"),
            Self::Github => ("mcp-github-bearer", "MAOS_MCP_GITHUB_BEARER"),
            Self::CitationGraph => (
                "mcp-citation-graph-bearer",
                "MAOS_MCP_CITATION_GRAPH_BEARER",
            ),
        }
    }

    /// (`as_str`, `environment_variable`) of this server's OAuth client secret.
    const fn client_secret_names(self) -> (&'static str, &'static str) {
        match self {
            Self::Calendar => (
                "mcp-calendar-oauth-client-secret",
                "MAOS_MCP_CALENDAR_OAUTH_CLIENT_SECRET",
            ),
            Self::Slack => (
                "mcp-slack-oauth-client-secret",
                "MAOS_MCP_SLACK_OAUTH_CLIENT_SECRET",
            ),
            Self::Linear => (
                "mcp-linear-oauth-client-secret",
                "MAOS_MCP_LINEAR_OAUTH_CLIENT_SECRET",
            ),
            Self::Figma => (
                "mcp-figma-oauth-client-secret",
                "MAOS_MCP_FIGMA_OAUTH_CLIENT_SECRET",
            ),
            Self::Web => (
                "mcp-web-oauth-client-secret",
                "MAOS_MCP_WEB_OAUTH_CLIENT_SECRET",
            ),
            Self::Arxiv => (
                "mcp-arxiv-oauth-client-secret",
                "MAOS_MCP_ARXIV_OAUTH_CLIENT_SECRET",
            ),
            Self::Github => (
                "mcp-github-oauth-client-secret",
                "MAOS_MCP_GITHUB_OAUTH_CLIENT_SECRET",
            ),
            Self::CitationGraph => (
                "mcp-citation-graph-oauth-client-secret",
                "MAOS_MCP_CITATION_GRAPH_OAUTH_CLIENT_SECRET",
            ),
        }
    }

    /// The server's upper-case name inside its `MAOS_MCP_<SERVER>_…` variables.
    pub const fn env_stem(self) -> &'static str {
        match self {
            Self::Calendar => "CALENDAR",
            Self::Slack => "SLACK",
            Self::Linear => "LINEAR",
            Self::Figma => "FIGMA",
            Self::Web => "WEB",
            Self::Arxiv => "ARXIV",
            Self::Github => "GITHUB",
            Self::CitationGraph => "CITATION_GRAPH",
        }
    }
}

impl SecretKey {
    pub const ALL: [Self; 23] = [
        Self::AnthropicApiKey,
        Self::OpenAiApiKey,
        Self::GeminiApiKey,
        Self::KimiApiKey,
        Self::McpBearer(McpServer::Calendar),
        Self::McpBearer(McpServer::Slack),
        Self::McpBearer(McpServer::Linear),
        Self::McpBearer(McpServer::Figma),
        Self::McpBearer(McpServer::Web),
        Self::McpBearer(McpServer::Arxiv),
        Self::McpBearer(McpServer::Github),
        Self::McpBearer(McpServer::CitationGraph),
        Self::McpClientSecret(McpServer::Calendar),
        Self::McpClientSecret(McpServer::Slack),
        Self::McpClientSecret(McpServer::Linear),
        Self::McpClientSecret(McpServer::Figma),
        Self::McpClientSecret(McpServer::Web),
        Self::McpClientSecret(McpServer::Arxiv),
        Self::McpClientSecret(McpServer::Github),
        Self::McpClientSecret(McpServer::CitationGraph),
        Self::KmsBearer,
        Self::OtlpBearer,
        Self::SiemClientKey,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AnthropicApiKey => "anthropic-api-key",
            Self::OpenAiApiKey => "openai-api-key",
            Self::GeminiApiKey => "gemini-api-key",
            Self::KimiApiKey => "kimi-api-key",
            Self::McpBearer(server) => server.bearer_names().0,
            Self::McpClientSecret(server) => server.client_secret_names().0,
            Self::KmsBearer => "kms-bearer",
            Self::OtlpBearer => "otlp-bearer",
            Self::SiemClientKey => "siem-client-key",
        }
    }

    pub const fn environment_variable(self) -> &'static str {
        match self {
            Self::AnthropicApiKey => "MAOS_ANTHROPIC_API_KEY",
            Self::OpenAiApiKey => "MAOS_OPENAI_API_KEY",
            Self::GeminiApiKey => "MAOS_GEMINI_API_KEY",
            Self::KimiApiKey => "MAOS_KIMI_API_KEY",
            Self::McpBearer(server) => server.bearer_names().1,
            Self::McpClientSecret(server) => server.client_secret_names().1,
            Self::KmsBearer => "MAOS_KMS_BEARER",
            Self::OtlpBearer => "MAOS_OTLP_BEARER",
            Self::SiemClientKey => "MAOS_SIEM_CLIENT_KEY",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretDeleteStatus {
    Removed,
    Absent,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretStoreError {
    #[error("secret store unavailable: {0}")]
    Unavailable(String),
    #[error("secret store access failed: {0}")]
    Access(String),
    #[error("secret value is not valid UTF-8")]
    InvalidEncoding,
}

pub trait SecretStore: Send + Sync {
    /// Class: data-movement
    ///
    /// Materialize one known credential. `None` means the backend is healthy
    /// but carries no value for that name.
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretStoreError>;
    /// Store or replace one known credential.
    fn put(&self, key: SecretKey, value: &str) -> Result<(), SecretStoreError>;

    /// Class: data-movement
    ///
    /// Delete exactly one known credential. There is deliberately no list or
    /// collection-delete operation.
    fn delete(&self, key: SecretKey) -> Result<SecretDeleteStatus, SecretStoreError>;

    /// Class: supervision
    ///
    /// Whether the backend can currently accept an operation.
    fn is_healthy(&self) -> bool;
}
