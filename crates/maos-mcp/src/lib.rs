#![forbid(unsafe_code)]

//! `maos-mcp` — Model Context Protocol client (ADR-008).
//!
//! Three transports (stdio / SSE / Streamable HTTP) per MCP 2024-11-05 +
//! 2025-03 bindings; Streamable HTTP is the v0.5-α default.
//!
//! Consumer-facing surface: `McpClient::call(server, tool, args)`.
//! Per-server transport selection is operator-configurable via the
//! `[mcp].servers[i].transport` manifest field.
//!
//! The kernel-side capability-mediation adapter lives in
//! `maos-kernel-core::mcp::McpClientAdapter` — this crate provides ONLY
//! the wire-protocol implementation.  No capability tokens are checked here.

pub mod client;
pub mod drivers;
#[cfg(any(test, feature = "fixture_replay"))]
pub mod fixture_replay;
/// Story 23-1 — MCP authorization 2026-07-28, client-credentials extension.
#[cfg(feature = "oauth")]
pub mod oauth;
pub mod transport;

// Re-export the trait (primary port abstraction) and the concrete impl.
pub use client::{McpClientImpl, McpServerEntry, ScopedMcpClient};
pub use transport::{McpTransport, McpTransportError, ScopedIo};

/// Story 7.2 (closes 5.5d Medium #23) — `McpClient` trait abstraction.
///
/// The concrete `client::McpClientImpl` struct gets a blanket impl of
/// `McpClient` so all existing call sites keep working; consumers should
/// migrate to `Arc<dyn McpClient + Send + Sync>` for new code. The
/// minimal trait surface lifts ONLY the `call` method — wider MCP port
/// refactor (streaming, batching, server-side abstractions) is v0.7+ scope
/// per the Story 5.5d remediation #21 deferral.
pub trait McpClient: Send + Sync {
    fn call(
        &self,
        server_name: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<maos_domain::ports::mcp::McpCallResponse, maos_domain::ports::mcp::McpError>;

    /// Story 23.9 (D-23-9-41) — everything before the intent row: negotiation,
    /// the probe and token acquisition. Sends no mutating byte. The default
    /// refuses (`NotDispatched(NoScopedTransport)`), so existing implementers
    /// compile unchanged.
    fn prepare_write(
        &self,
        _server: &str,
        _tool: &str,
        _args: serde_json::Value,
    ) -> Result<Box<dyn PreparedWrite>, maos_domain::ports::mcp::McpError> {
        Err(maos_domain::ports::mcp::McpError::NotDispatched(
            maos_domain::ports::mcp::NotDispatchedReason::NoScopedTransport,
        ))
    }
}

/// Story 23.9 (D-23-9-41) — a write prepared by [`McpClient::prepare_write`].
///
/// `send` is the only method that sends the request. It takes the permit by
/// value and validates `permit.scope_id()` against the scope it was prepared
/// with before any I/O (`NotDispatched(PermitMismatch)`).
pub trait PreparedWrite: Send {
    fn send(
        self: Box<Self>,
        permit: maos_domain::ports::mcp::WritePermit,
    ) -> Result<maos_domain::ports::mcp::McpCallResponse, maos_domain::ports::mcp::McpError>;
}

impl McpClient for client::McpClientImpl {
    fn call(
        &self,
        server_name: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<maos_domain::ports::mcp::McpCallResponse, maos_domain::ports::mcp::McpError> {
        client::McpClientImpl::call(self, server_name, tool, args)
    }
}
