//! Story 39.5 — the MCP face on this Host: `maos-mcp-server` on the shared async TLS driver, its tasks in the
//! directed-task registry under origin `mcp`. The credential check is injected ([`ListenerDeps::authenticator`]).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use maos_mcp_server::{
    AuthFailure, Authenticator, Backend, Caller, Face, FaceConfig, Limits, Refusal, Task,
};

use crate::a2a_view::iso_ms;
use crate::directed_task::{AcceptError, DirectedTasks, RecoveryState};
use crate::host_config::{refuse, HostConfigError, HostConfigKind};
use crate::host_mcp::{McpHostConfig, MCP_PATH};
use crate::tls_listener::{async_face, AsyncDriver, AsyncTlsServer, EndpointConfig, KeySource};

/// The largest request body: a task text and its envelope.
const MAX_BODY_BYTES: usize = 256 * 1024;
/// The largest task text, as on A2A.
pub const MAX_TEXT_BYTES: usize = 32 * 1024;

/// The authenticator of a face that has no token check yet: no credential names a caller.
pub struct NoCallers;

#[async_trait::async_trait]
impl Authenticator for NoCallers {
    async fn authenticate(&self, bearer: Option<&str>) -> Result<Caller, AuthFailure> {
        Err(match bearer {
            None => AuthFailure::Missing,
            Some(_) => AuthFailure::Rejected,
        })
    }
}

pub struct ListenerDeps {
    pub config: Arc<McpHostConfig>,
    pub tasks: Arc<DirectedTasks>,
    pub authenticator: Arc<dyn Authenticator>,
    /// How long a result is kept, from `[host.tasks] result_retention_days`.
    pub retention_ms: u64,
}

/// The running face.
pub struct McpListener {
    server: AsyncTlsServer,
}

impl McpListener {
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.server.local_addr()
    }

    /// Resolves when the accept loop ends on its own.
    pub async fn exited(&self) {
        self.server.exited().await;
    }

    pub async fn shutdown(mut self) {
        self.server.shutdown().await;
    }
}

struct Tasks {
    tasks: Arc<DirectedTasks>,
    expose: BTreeMap<String, String>,
    retention_ms: u64,
}

#[async_trait::async_trait]
impl Backend for Tasks {
    async fn run_task(
        &self,
        caller: &str,
        alias: &str,
        text: &str,
        key: &str,
    ) -> Result<Task, Refusal> {
        let spirit = self.expose.get(alias).ok_or(Refusal::Unavailable)?.clone();
        let tasks = Arc::clone(&self.tasks);
        let retention_ms = self.retention_ms;
        let (caller, text, key) = (caller.to_owned(), text.to_owned(), key.to_owned());
        // The accept commits the store and writes the log: off the async workers.
        tokio::task::spawn_blocking(move || {
            let accepted = tasks
                .accept_caller(&caller, &spirit, &text, &key)
                .map_err(refusal)?;
            // Read back what was committed: a replayed key answers the task it already named, as it stands now.
            let record = tasks
                .get(&accepted.task_id)
                .ok()
                .flatten()
                .ok_or(Refusal::Unavailable)?;
            let outside = tasks
                .outside(&accepted.task_id)
                .ok()
                .flatten()
                .ok_or(Refusal::Unavailable)?;
            Ok(Task {
                task_id: record.task_id,
                status: outside.word.mcp,
                status_message: outside.word.phrase.text(),
                created_at: iso_ms(record.accepted_ns),
                last_updated_at: iso_ms(record.ended_ns.unwrap_or(record.accepted_ns)),
                ttl_ms: retention_ms,
            })
        })
        .await
        .unwrap_or(Err(Refusal::Unavailable))
    }
}

fn refusal(error: AcceptError) -> Refusal {
    match error {
        AcceptError::QueueFull { .. } => Refusal::QuotaExceeded,
        AcceptError::Conflict => Refusal::KeyReused,
        AcceptError::NotDirectable
        | AcceptError::ShuttingDown
        | AcceptError::Log(_)
        | AcceptError::AssertionInvalid
        | AcceptError::Store { .. } => Refusal::Unavailable,
    }
}

/// Check the exposed Spirits, then bind. The audiences are claimed before any listener binds
/// ([`crate::tls_listener::claim_face_audiences`]).
///
/// # Errors
/// A typed boot refusal; nothing is listening on an error.
pub async fn start(deps: ListenerDeps) -> Result<McpListener, HostConfigError> {
    let ListenerDeps {
        config,
        tasks,
        authenticator,
        retention_ms,
    } = deps;
    let refuse_mcp = |detail: String| refuse(HostConfigKind::Mcp, detail);
    // As the A2A face: no outside word is told before boot recovery has classified what an earlier process left.
    if tasks.recovery_state() == RecoveryState::Booting {
        return Err(refuse_mcp(
            "the task store has not finished its recovery: the face does not bind".to_owned(),
        ));
    }
    for (alias, spirit) in &config.expose {
        if !tasks.is_directable(spirit) {
            return Err(refuse_mcp(format!(
                "expose.alias {alias:?}: its Spirit is not directable on this Host"
            )));
        }
    }
    let limits = config.limits;
    let face = Arc::new(Face::new(
        FaceConfig {
            path: MCP_PATH.to_owned(),
            allowed_origins: config.allowed_origins.clone(),
            max_body_bytes: MAX_BODY_BYTES,
            max_text_bytes: MAX_TEXT_BYTES,
            limits: Limits {
                in_flight: limits.caller_in_flight,
                rate_per_sec: limits.rate_per_sec,
                rate_burst: limits.rate_burst,
            },
        },
        authenticator,
        Arc::new(Tasks {
            tasks,
            expose: config.expose.iter().cloned().collect(),
            retention_ms,
        }),
    ));
    let endpoint = EndpointConfig {
        bind: config.bind,
        cert: config.tls_cert.clone(),
        key: KeySource::Pem(config.tls_key_pem.clone()),
        limits: crate::host_remote_door::RemoteDoorLimits {
            connections: limits.connections,
            ..Default::default()
        },
    };
    let server = AsyncDriver::start(
        &endpoint,
        async_face(move |conn, _counters| Arc::clone(&face).serve(conn)),
    )
    .await
    .map_err(|error| refuse_mcp(error.detail))?;
    Ok(McpListener { server })
}
