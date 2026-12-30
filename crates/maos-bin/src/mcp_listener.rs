//! The MCP face on this Host: `maos-mcp-server` on the shared async TLS driver (Story 39.5), its tasks in the
//! directed-task registry under origin `mcp`. Story 39.6 — a caller is an enrolled `(issuer, subject)` whose token
//! names this server ([`authenticator`]); a right needs both the token's scope and the operator's grant, and the
//! grant is read through the consent entry the A2A face uses ([`ReachAuthority`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Semaphore;

use maos_a2a_core::cohort::ConsentRuptureSink;
use maos_a2a_core::{ConsentAllowlists, ConsentRefusalKind};
use maos_domain::ports::identity_assertion::{AuthenticatedPrincipal, IdentityAssertionPort};
use maos_mcp_server::{
    AuthFailure, Authenticator, Backend, Caller, Face, FaceConfig, Limits, Metadata, Refusal, Task,
    SCOPE_READ, SCOPE_RUN,
};

use crate::a2a_listener::DiscoveryParts;
use crate::a2a_view::iso_ms;
use crate::directed_task::{AcceptError, DirectedTasks, RecoveryState};
use crate::host_config::{refuse, HostConfigError, HostConfigKind};
use crate::host_mcp::{McpClient, McpHostConfig, INTENT_RUN, MCP_PATH};
use crate::reach_authority::{ReachAuthority, ReachFace};
use crate::tls_listener::{async_face, AsyncDriver, AsyncTlsServer, EndpointConfig, KeySource};

/// Where RFC 9728 puts the metadata of the resource `<public_url>/mcp`.
pub const METADATA_PATH: &str = "/.well-known/oauth-protected-resource/mcp";

/// The largest request body: a task text and its envelope.
const MAX_BODY_BYTES: usize = 256 * 1024;
/// The largest task text, as on A2A.
pub const MAX_TEXT_BYTES: usize = 32 * 1024;

/// Token verifications at once. A request holds no caller before its token is verified, so no per-caller limit
/// covers this step.
const MAX_VERIFICATIONS: usize = 16;

/// Verify `token`, off the async workers and bounded in time and number. The slot is held until the verification
/// itself ends: a request that gives up does not free it, so abandoned requests cannot pile up verifications that
/// wait on a key refresh.
pub async fn verify_bounded(
    slots: &Arc<Semaphore>,
    verifier: Arc<dyn IdentityAssertionPort>,
    token: String,
) -> Result<AuthenticatedPrincipal, AuthFailure> {
    let slot = Arc::clone(slots)
        .try_acquire_owned()
        .map_err(|_| AuthFailure::Rejected)?;
    tokio::time::timeout(
        crate::a2a_listener::VERIFY_BOUND,
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            verifier.verify(&token)
        }),
    )
    .await
    .map_err(|_| AuthFailure::Rejected)?
    .map_err(|_| AuthFailure::Rejected)?
    .map_err(|_| AuthFailure::Rejected)
}

struct Enrolled {
    slots: Arc<Semaphore>,
    clients: Vec<McpClient>,
    /// One verifier per enrolled issuer, each for this server's audience only.
    verifiers: HashMap<String, Arc<dyn IdentityAssertionPort>>,
}

/// The authenticator of the enrolled clients: everyone else is refused.
///
/// # Errors
/// A typed `host_config_mcp` refusal: an issuer whose keys cannot be read or discovered.
pub fn authenticator(
    config: &McpHostConfig,
    mut discovery: Option<DiscoveryParts>,
    declarations: &maos_domain::outbound_declaration::Declarations,
) -> Result<Arc<dyn Authenticator>, HostConfigError> {
    let issuers: BTreeSet<&str> = config
        .clients
        .iter()
        .map(|client| client.issuer.as_str())
        .collect();
    let mut verifiers = HashMap::new();
    for issuer in issuers {
        let verifier = crate::a2a_listener::verifier_for(
            issuer,
            config.issuer_jwks.get(issuer).map(PathBuf::as_path),
            &config.audience,
            &mut discovery,
            declarations,
        )
        .map_err(|error| refuse(HostConfigKind::Mcp, error))?;
        verifiers.insert(issuer.to_owned(), verifier);
    }
    Ok(Arc::new(Enrolled {
        slots: Arc::new(Semaphore::new(MAX_VERIFICATIONS)),
        clients: config.clients.clone(),
        verifiers,
    }))
}

#[async_trait::async_trait]
impl Authenticator for Enrolled {
    async fn authenticate(&self, bearer: Option<&str>) -> Result<Caller, AuthFailure> {
        let token = bearer.ok_or(AuthFailure::Missing)?.to_owned();
        // The unverified `iss` only picks a verifier; nothing it says is believed until that verifier accepts.
        // maos-control: reach_authority
        let issuer = crate::a2a_listener::unverified_issuer(&token).ok_or(AuthFailure::Rejected)?;
        let verifier = self
            .verifiers
            .get(&issuer)
            .cloned()
            .ok_or(AuthFailure::Rejected)?;
        let principal = verify_bounded(&self.slots, verifier, token).await?;
        if principal.issuer != issuer {
            return Err(AuthFailure::Rejected);
        }
        let attribute = |name: &str| principal.attributes.get(name).map(String::as_str);
        let presented = attribute("azp").or_else(|| attribute("client_id"));
        let client = self
            .clients
            .iter()
            .find(|client| {
                client.issuer == principal.issuer
                    && client.subject == principal.subject
                    && client
                        .client_id
                        .as_deref()
                        .is_none_or(|pinned| presented == Some(pinned))
            })
            .ok_or(AuthFailure::Rejected)?;
        let scopes = attribute("scope")
            .or_else(|| attribute("scp"))
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect();
        Ok(Caller {
            name: client.name.clone(),
            scopes,
        })
    }
}

pub struct ListenerDeps {
    pub config: Arc<McpHostConfig>,
    pub tasks: Arc<DirectedTasks>,
    /// [`authenticator`], or a test's.
    pub authenticator: Arc<dyn Authenticator>,
    /// The primary Transparency Log's rupture sink: a denied caller leaves a row, as on A2A.
    pub rupture: Arc<dyn ConsentRuptureSink>,
    /// How long a result is kept, from `[host.tasks] result_retention_days`.
    pub retention_ms: u64,
}

/// The running face.
pub struct McpListener {
    server: AsyncTlsServer,
    face: Arc<Face>,
    report: tokio::task::JoinHandle<()>,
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

    /// Requests refused because they carried the operator door's credential header.
    #[must_use]
    pub fn door_credential_refusals(&self) -> u64 {
        self.face.door_credential_refusals()
    }

    pub async fn shutdown(mut self) {
        self.server.shutdown().await;
        self.report.abort();
        report_refusals(&self.face, 0);
    }
}

struct Tasks {
    tasks: Arc<DirectedTasks>,
    authority: ReachAuthority,
    clients: Vec<McpClient>,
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
        // A malformed alias never reaches a row.
        if !maos_a2a_http::valid_alias(alias) {
            return Err(Refusal::NotGranted);
        }
        let client = self
            .clients
            .iter()
            .find(|client| client.name == caller)
            .ok_or(Refusal::NotGranted)?;
        // An alias this Host does not expose is denied by the same chain, with the same row.
        let spirit = self.expose.get(alias);
        let granted = spirit.map_or_else(
            || ConsentAllowlists {
                send_allowlist: Vec::new(),
                accept_allowlist: Vec::new(),
            },
            |_| client.allowlists_for(alias),
        );
        self.authority
            .admit(ReachFace::Mcp, caller, alias, &granted, INTENT_RUN)
            .await
            .map_err(|refusal| match refusal {
                ConsentRefusalKind::Denied => Refusal::NotGranted,
                _ => Refusal::Unavailable,
            })?;
        let spirit = spirit.ok_or(Refusal::NotGranted)?.clone();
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

/// The one stderr line of the refusals that leave no row, when there are more than `told`; the count told.
fn report_refusals(face: &Face, told: u64) -> u64 {
    let count = face.door_credential_refusals();
    if count > told {
        eprintln!("maos: mcp auth refusals: door_credential={count}");
    }
    count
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
        rupture,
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
    let issuers: BTreeSet<&str> = config
        .clients
        .iter()
        .map(|client| client.issuer.as_str())
        .collect();
    let metadata = Metadata {
        path: METADATA_PATH.to_owned(),
        url: format!("{}{METADATA_PATH}", config.public_url),
        document: serde_json::json!({
            "resource": config.audience,
            "authorization_servers": issuers,
            "bearer_methods_supported": ["header"],
            "scopes_supported": [SCOPE_RUN, SCOPE_READ],
        }),
    };
    let authority = ReachAuthority::new(rupture).await;
    let face = Arc::new(Face::new(
        FaceConfig {
            path: MCP_PATH.to_owned(),
            allowed_origins: config.allowed_origins.clone(),
            max_body_bytes: MAX_BODY_BYTES,
            max_text_bytes: MAX_TEXT_BYTES,
            metadata: Some(metadata),
            limits: Limits {
                in_flight: limits.caller_in_flight,
                rate_per_sec: limits.rate_per_sec,
                rate_burst: limits.rate_burst,
            },
        },
        authenticator,
        Arc::new(Tasks {
            tasks,
            authority,
            clients: config.clients.clone(),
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
    let served = Arc::clone(&face);
    let server = AsyncDriver::start(
        &endpoint,
        async_face(move |conn, _counters| Arc::clone(&served).serve(conn)),
    )
    .await
    .map_err(|error| refuse_mcp(error.detail))?;
    let counted = Arc::clone(&face);
    let report = tokio::spawn(async move {
        let mut told = 0;
        let mut every = tokio::time::interval(crate::a2a_listener::REFUSAL_REPORT_INTERVAL);
        loop {
            every.tick().await;
            told = report_refusals(&counted, told);
        }
    });
    Ok(McpListener {
        server,
        face,
        report,
    })
}
