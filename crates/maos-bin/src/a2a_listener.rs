#![forbid(unsafe_code)]

//! Story 23-5 — the A2A v1.0 listener's composition: the `[host.a2a]` table becomes a
//! supervised TLS listener over the real [`A2aAuthority`] and [`DirectedTasks`].
//!
//! Nothing here runs unless the Host file has `[host.a2a]`: [`start`] is the only entry and
//! the composition root calls it only for a present table, so an absent table opens no
//! thread, socket or file.
//!
//! * **Credentials.** A bearer is verified by the verifier of its own issuer and of the
//!   audience of the interface it was sent to (the configured `audience`, else
//!   `<public_url>/a2a/<alias>`). The token's unverified `iss` only SELECTS among the
//!   configured verifiers (an unknown issuer selects none and is refused); each verifier
//!   trusts exactly its one issuer. The verified `(issuer, subject)` must equal a
//!   configured peer's, byte for byte. A client certificate decides alone, by its SHA-256
//!   fingerprint.
//! * **Consent.** Every method calls [`A2aAuthority::authorize`] first; reads are scoped to
//!   the caller's own tasks by the authority.
//! * **Card key.** One ES256 key, `<data root>/a2a/card-signing-key.p8`, `0600`, created on
//!   first enable; its public JWK is written beside it. `maos purge` names the directory.
//! * **Supervision.** The server runs as one task owned by [`A2aListener`]; the root stops it
//!   with [`A2aListener::shutdown`] and learns of an unexpected end through
//!   [`A2aListener::exited`].

use crate::a2a_authority::{A2aAuthority, AuthorityRefusal, Authorized, CancelOutcome};
use crate::a2a_view;
use crate::directed_task::{AcceptError, DirectedTasks, Outside, RecoveryState, TaskRecord};
use crate::host_a2a::{A2aCredential, A2aHostConfig, INTENT_CANCEL, INTENT_READ, INTENT_SEND};
use crate::host_config::{refuse, HostConfigError, HostConfigKind};
use async_trait::async_trait;
use base64::Engine as _;
use maos_a2a_core::cohort::ConsentRuptureSink;
use maos_a2a_core::PeerCertFingerprint;
use maos_a2a_http::types::{Task, TaskPage};
use maos_a2a_http::{
    build_card, A2aBackend, A2aError, A2aServer, AuthFailure, Authenticator, CallContext, CardSet,
    CardSigner, Counters, Dispatcher, GetTaskRequest, Limits, ListTasksRequest, PublicCardInput,
    SendRequest, ServerLimits, SystemClock,
};
use maos_domain::ports::IdentityAssertionPort;
use maos_sso::{OidcAlgorithm, OidcVerifier};
use std::collections::{BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{oneshot, Notify, Semaphore};

/// The card-signing key file inside the key directory.
pub const KEY_FILE: &str = "card-signing-key.p8";
/// The public JWK written beside it, for out-of-band distribution.
pub const PUBLIC_JWK_FILE: &str = "card-signing-key.pub.jwk";

/// How long one credential check may take: twice the discovering verifier's own wait for a
/// refresh it asked for. A check that misses it is a refusal.
pub(crate) const VERIFY_BOUND: Duration =
    Duration::from_secs(2 * maos_sso::discovery::DEFAULT_VERIFY_WAIT.as_secs());
/// The algorithms a peer's token may be signed with (as 23-2).
const ALGORITHMS: [OidcAlgorithm; 2] = [OidcAlgorithm::Rs256, OidcAlgorithm::Es256];

fn refuse_a2a(detail: impl Into<String>) -> HostConfigError {
    refuse(HostConfigKind::A2a, detail)
}

/// What a card says about a Spirit: the manifest's `[class]` description and version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardText {
    pub description: String,
    pub version: String,
}

/// The card text of a manifest document, `None` when it has no valid `[class]`.
pub fn card_text_of_manifest(manifest_toml: &str) -> Option<CardText> {
    let class = maos_manifest::ManifestDocument::parse(manifest_toml.as_bytes())
        .ok()?
        .class_section()
        .ok()??;
    Some(CardText {
        description: class.description,
        version: class.version,
    })
}

/// Where a discovering verifier fetches keys and reads time.
pub struct DiscoveryParts {
    pub fetcher: Arc<dyn maos_sso::discovery::Fetcher>,
    pub clock: Arc<dyn maos_sso::discovery::Clock>,
}

impl DiscoveryParts {
    /// `TimedHttp` (bounded timeouts, 64 KiB bodies) behind the strict outbound policy and the
    /// bounded resolver, built by the one factory in class `oidc`; an `oidc=` declaration admits
    /// exactly its endpoint on top. The listener keeps its own adapter (D-35.2-08 A).
    #[must_use]
    pub fn production(declarations: &maos_domain::outbound_declaration::Declarations) -> Self {
        let port = crate::outbound_io::for_class(
            maos_domain::outbound_declaration::OutboundClass::Oidc,
            declarations,
            crate::bounded_resolver::system(),
            maos_domain::outbound::OutboundPolicy::strict(),
            crate::outbound_io::Inner::TimedHttp(maos_secrets::timed_http::Timeouts::default()),
        );
        Self {
            fetcher: Arc::new(maos_sso::discovery::IoFetcher::new(port)),
            clock: Arc::new(maos_sso::discovery::MonotonicClock::new()),
        }
    }
}

/// What the composition root hands the listener.
pub struct ListenerDeps {
    pub config: Arc<A2aHostConfig>,
    pub tasks: Arc<DirectedTasks>,
    /// The primary Transparency Log's rupture sink (the one the cohort daemon uses).
    pub rupture: Arc<dyn ConsentRuptureSink>,
    pub log: Arc<maos_iac::TransparencyLogAdapter>,
    /// The directory of the card-signing key.
    pub key_dir: PathBuf,
    /// Card text by Spirit id (from the admitted manifest).
    pub card_text: Box<dyn Fn(&str) -> Option<CardText> + Send + Sync>,
    /// Key discovery for issuers without a static JWKS; `None` builds the production one on
    /// first need.
    pub discovery: Option<DiscoveryParts>,
    /// The operator's `outbound_private` declarations (class `oidc` for key discovery).
    pub declarations: maos_domain::outbound_declaration::Declarations,
    /// The operator door's SSO audience (`MAOS_SSO_AUDIENCE`), read by the caller. A configured
    /// `[host.a2a].audience` equal to it is refused at start (D-23-5-17 A).
    pub door_audience: Option<String>,
}

/// The running listener, owned by the composition root.
pub struct A2aListener {
    local_addr: SocketAddr,
    counters: Arc<Counters>,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
    exited: Arc<Notify>,
    reporter: Option<tokio::task::JoinHandle<()>>,
}

impl A2aListener {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn counters(&self) -> &Arc<Counters> {
        &self.counters
    }

    /// Resolves when the server task ended without being asked to (a panic included).
    pub async fn exited(&self) {
        self.exited.notified().await;
    }

    /// Stop accepting, drop open connections and join the server task.
    pub async fn shutdown(mut self) {
        if let Some(reporter) = self.reporter.take() {
            reporter.abort();
        }
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            if let Err(error) = task.await {
                eprintln!("maos: A2A listener task failed during shutdown: {error}");
            }
        }
    }
}

impl Drop for A2aListener {
    fn drop(&mut self) {
        if let Some(reporter) = self.reporter.take() {
            reporter.abort();
        }
        // A listener dropped without `shutdown` must not outlive its owner.
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Wakes the supervisor when the server task ends, normally or by unwinding.
struct ExitGuard(Arc<Notify>);

impl Drop for ExitGuard {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

/// How seldom, at most, the refusal counters reach stderr.
pub const REFUSAL_REPORT_INTERVAL: Duration = Duration::from_secs(30);

/// The authentication-refusal counters, and nothing else: no identity, token, certificate or
/// address ever reaches the report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AuthRefusalCounts {
    pub no_credential: u64,
    pub refused_certificate: u64,
    pub refused_bearer: u64,
    pub identity_not_admitted: u64,
    pub rate_limited: u64,
    pub door_credential: u64,
}

impl AuthRefusalCounts {
    #[must_use]
    pub fn of(counters: &Counters) -> Self {
        Self {
            no_credential: Counters::get(&counters.auth_missing),
            refused_certificate: Counters::get(&counters.auth_cert_refused),
            refused_bearer: Counters::get(&counters.auth_bearer_refused),
            identity_not_admitted: Counters::get(&counters.auth_not_admitted),
            rate_limited: Counters::get(&counters.rate_limited),
            door_credential: Counters::get(&counters.door_credential_refused),
        }
    }

    /// The one stderr line.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "maos: a2a auth refusals: no_credential={} refused_certificate={} refused_bearer={} \
             identity_not_admitted={} rate_limited={} door_credential={}",
            self.no_credential,
            self.refused_certificate,
            self.refused_bearer,
            self.identity_not_admitted,
            self.rate_limited,
            self.door_credential
        )
    }
}

/// Decides when a report is due: only when a counter moved since the last report, and at most
/// once per [`REFUSAL_REPORT_INTERVAL`].
#[derive(Debug, Default)]
pub struct RefusalReporter {
    last_at: Option<std::time::Instant>,
    last: AuthRefusalCounts,
}

impl RefusalReporter {
    /// The line to print at `now` for the current `counts`, if one is due.
    pub fn poll(&mut self, now: std::time::Instant, counts: AuthRefusalCounts) -> Option<String> {
        if counts == self.last {
            return None;
        }
        if let Some(at) = self.last_at {
            if now.saturating_duration_since(at) < REFUSAL_REPORT_INTERVAL {
                return None;
            }
        }
        self.last_at = Some(now);
        self.last = counts;
        Some(counts.line())
    }
}

/// Build and start the listener for a validated `[host.a2a]` table.
///
/// # Errors
/// A typed `host_config_a2a` refusal: an exposed Spirit that is not directable or has no
/// card text, an unreadable or insecure key, bad TLS material, an unbuildable verifier or
/// an address that cannot be bound. Nothing is left running on an error.
pub async fn start(deps: ListenerDeps) -> Result<A2aListener, HostConfigError> {
    start_inner(deps, None).await
}

/// [`start`] with the blocking-send bound replaced by `wait` (the configured
/// `blocking_wait_secs` counts whole seconds). A test seam: it lets a test place the bound
/// before or after a held turn by construction instead of by sleeping on the wall clock.
///
/// # Errors
/// As [`start`].
#[doc(hidden)]
pub async fn start_with_blocking_wait(
    deps: ListenerDeps,
    wait: Duration,
) -> Result<A2aListener, HostConfigError> {
    start_inner(deps, Some(wait)).await
}

async fn start_inner(
    deps: ListenerDeps,
    wait_override: Option<Duration>,
) -> Result<A2aListener, HostConfigError> {
    let ListenerDeps {
        config,
        tasks,
        rupture,
        log,
        key_dir,
        card_text,
        discovery,
        declarations,
        door_audience,
    } = deps;

    if !config.listens() {
        return Err(refuse_a2a(
            "[host.a2a] has outbound entries only: it opens no listener",
        ));
    }
    // E39: no outside word is told before boot recovery has classified the tasks an earlier process left, so the
    // face is not bound while it runs.
    if tasks.recovery_state() != RecoveryState::BootComplete {
        return Err(refuse_a2a(
            "the task store has not finished its recovery: the face does not bind",
        ));
    }
    // The audience registry (AD-21, D-35.9-09 A): the door's `sso_audience` against every
    // effective A2A audience, refused `host_config_a2a`.
    let mut audiences = crate::tls_listener::AudienceRegistry::default();
    audiences.claim(crate::tls_listener::Face::Door, door_audience)?;
    audiences.claim(crate::tls_listener::Face::A2a, config.effective_audiences())?;

    let mut texts = Vec::with_capacity(config.expose.len());
    for entry in &config.expose {
        if !tasks.is_directable(&entry.spirit) {
            return Err(refuse_a2a(format!(
                "expose.alias {:?}: its Spirit is not directable on this Host",
                entry.alias
            )));
        }
        let text = card_text(&entry.spirit).ok_or_else(|| {
            refuse_a2a(format!(
                "expose.alias {:?}: its Spirit has no admitted manifest [class]",
                entry.alias
            ))
        })?;
        texts.push((entry.alias.clone(), text));
    }

    let (bearer, mtls) =
        config
            .peers
            .iter()
            .fold((false, false), |(b, m), peer| match peer.credential {
                A2aCredential::Bearer { .. } => (true, m),
                A2aCredential::Mtls { .. } => (b, true),
            });
    let mut unsigned = Vec::with_capacity(texts.len());
    for (alias, text) in &texts {
        let card = build_card(&PublicCardInput {
            alias,
            description: &text.description,
            version: &text.version,
            public_url: &config.public_url,
            bearer,
            mtls,
        })
        .map_err(|e| refuse_a2a(format!("card {alias:?}: {e:?}")))?;
        unsigned.push((alias.clone(), card));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let issued = crate::a2a_card_issue::issue(&key_dir, unsigned, now)
        .map_err(|error| refuse_a2a(format!("card key: {error}")))?;
    // One row per served alias records what this boot signed it with; a Host that cannot record it serves nothing.
    for card in &issued.cards {
        let row = serde_json::json!({
            "alias": card.alias,
            "epoch": issued.epoch,
            "card_sha256": card.card_sha256,
            "kids": issued.kids,
        });
        // maos-control: a2a_card_issue
        log.try_append_telemetry_event("a2a.card_key", None, row.to_string().as_bytes())
            .map_err(|error| refuse_a2a(format!("card {:?}: {error}", card.alias)))?;
    }
    let cards = issued
        .cards
        .into_iter()
        .map(|card| (card.alias, card.card))
        .collect();
    let cards = CardSet::new(cards).map_err(|e| refuse_a2a(format!("cards: {e:?}")))?;

    let tls = tls_config(&config.tls_cert, &config.tls_key).map_err(refuse_a2a)?;
    let verifiers = build_verifiers(&config, discovery, &declarations).map_err(refuse_a2a)?;
    let authority = Arc::new(A2aAuthority::new(Arc::clone(&config), tasks, rupture).await);

    let backend = Arc::new(Backend::new(authority, log, wait_override));
    let dispatcher = Arc::new(Dispatcher::new(backend, Limits::default()));
    let authenticator = Arc::new(PeerAuthenticator {
        config: Arc::clone(&config),
        verifiers,
    });
    let limits = ServerLimits {
        max_connections: config.limits.connections as usize,
        per_peer_inflight: config.limits.peer_in_flight,
        peer_rate_per_sec: config.limits.rate_per_sec,
        peer_burst: config.limits.rate_burst,
        ..ServerLimits::default()
    };
    let counters = Arc::new(Counters::default());
    let server = A2aServer::new(
        tls,
        cards,
        authenticator,
        dispatcher,
        Arc::new(SystemClock),
        limits,
        Arc::clone(&counters),
    );
    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .map_err(|e| refuse_a2a(format!("bind {}: {e}", config.bind)))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| refuse_a2a(format!("bind {}: {e}", config.bind)))?;

    let (stop, stopped) = oneshot::channel::<()>();
    let exited = Arc::new(Notify::new());
    let guard = ExitGuard(Arc::clone(&exited));
    let task = tokio::spawn(async move {
        let _guard = guard;
        server
            .serve(listener, async {
                // A dropped sender stops the server too.
                let _ = stopped.await;
            })
            .await;
    });
    let reporter = {
        let counters = Arc::clone(&counters);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(REFUSAL_REPORT_INTERVAL);
            let mut reporter = RefusalReporter::default();
            loop {
                ticker.tick().await;
                if let Some(line) =
                    reporter.poll(std::time::Instant::now(), AuthRefusalCounts::of(&counters))
                {
                    eprintln!("{line}");
                }
            }
        })
    };
    Ok(A2aListener {
        local_addr,
        counters,
        stop: Some(stop),
        task: Some(task),
        exited,
        reporter: Some(reporter),
    })
}

// ------------------------------------------------------------------- card key

/// The card-signing key of `dir`: loaded when present (it must be a `0600` regular file),
/// else generated and written `0600`. The public JWK is (re)written beside it.
pub(crate) fn load_or_create_signer(dir: &Path) -> Result<CardSigner, String> {
    create_private_dir(dir)?;
    let key_path = dir.join(KEY_FILE);
    let pkcs8 = match read_private(&key_path)? {
        Some(bytes) => bytes,
        None => {
            let fresh = CardSigner::generate_pkcs8().map_err(|e| format!("generate: {e:?}"))?;
            // Written under a private temporary name, then linked into place: two Hosts
            // racing on first enable end with one key, never a torn or world-readable file.
            let tmp = dir.join(format!(".{KEY_FILE}.{}.tmp", std::process::id()));
            write_private(&tmp, &fresh)?;
            let linked = std::fs::hard_link(&tmp, &key_path);
            let _ = std::fs::remove_file(&tmp);
            match linked {
                Ok(()) => fresh,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    read_private(&key_path)?.ok_or("key vanished while being created")?
                }
                Err(e) => return Err(format!("{}: {e}", key_path.display())),
            }
        }
    };
    let signer = CardSigner::from_pkcs8(&pkcs8)
        .map_err(|_| format!("{}: not a P-256 PKCS#8 key", key_path.display()))?;
    let jwk = serde_json::to_vec_pretty(&signer.public_jwk()).map_err(|e| e.to_string())?;
    let public = dir.join(PUBLIC_JWK_FILE);
    let tmp = dir.join(format!(".{PUBLIC_JWK_FILE}.{}.tmp", std::process::id()));
    write_private(&tmp, &jwk)?;
    std::fs::rename(&tmp, &public).map_err(|e| format!("{}: {e}", public.display()))?;
    Ok(signer)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    // The rule of the Host's other private directories: a directory (never a symlink)
    // owned by this user with mode 0700.
    let meta = std::fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !meta.is_dir()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.permissions().mode() & 0o7777 != 0o700
    {
        return Err(format!(
            "{}: must be a 0700 directory owned by this user",
            dir.display()
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let _ = std::fs::remove_file(path);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The most a card-signing key file may hold (a PKCS#8 P-256 key is under 200 bytes).
const KEY_FILE_LIMIT: usize = 16 * 1024;

/// The bytes of `path`, `None` when it does not exist. A symlink, a non-regular file or a
/// file readable by anyone else is refused: a key that others could have read is not used.
pub(crate) fn read_private(path: &Path) -> Result<Option<Vec<u8>>, String> {
    crate::host_a2a::read_private_file(path, KEY_FILE_LIMIT)
}

// ------------------------------------------------------------------------ TLS

fn tls_config(cert: &Path, key: &Path) -> Result<Arc<rustls::ServerConfig>, String> {
    let (chain, key) = crate::tls_listener::load_pem(cert, key)?;
    maos_a2a_http::tls_server_config(chain, key).map_err(|e| format!("tls: {e}"))
}

// ------------------------------------------------------------- authentication

type VerifierKey = (String, String);

/// A verifier of `issuer`'s tokens for `audience`: from its static key file, else through OIDC discovery.
pub(crate) fn verifier_for(
    issuer: &str,
    jwks: Option<&Path>,
    audience: &str,
    discovery: &mut Option<DiscoveryParts>,
    declarations: &maos_domain::outbound_declaration::Declarations,
) -> Result<Arc<dyn IdentityAssertionPort>, String> {
    if let Some(path) = jwks {
        let keys =
            std::fs::read_to_string(path).map_err(|e| format!("jwks {}: {e}", path.display()))?;
        let verifier = OidcVerifier::from_static_jwks(&keys, &ALGORITHMS, &[issuer], audience)
            .map_err(|e| format!("jwks for {issuer:?}: {e}"))?;
        return Ok(Arc::new(verifier));
    }
    let parts = discovery.get_or_insert_with(|| DiscoveryParts::production(declarations));
    let verifier = maos_sso::discovery::DiscoveringVerifier::start(
        maos_sso::discovery::DiscoveryConfig::new(issuer),
        &ALGORITHMS,
        &[issuer],
        audience,
        Arc::clone(&parts.fetcher),
        Arc::clone(&parts.clock),
    )
    .map_err(|e| format!("discovery for {issuer:?}: {e}"))?;
    Ok(Arc::new(verifier))
}

/// One verifier per (issuer, audience): the issuer is trusted by its own verifier only.
fn build_verifiers(
    config: &A2aHostConfig,
    mut discovery: Option<DiscoveryParts>,
    declarations: &maos_domain::outbound_declaration::Declarations,
) -> Result<HashMap<VerifierKey, Arc<dyn IdentityAssertionPort>>, String> {
    let issuers: BTreeSet<&str> = config
        .peers
        .iter()
        .filter_map(|peer| match &peer.credential {
            A2aCredential::Bearer { issuer, .. } => Some(issuer.as_str()),
            A2aCredential::Mtls { .. } => None,
        })
        .collect();
    let audiences = config.effective_audiences();
    let mut verifiers: HashMap<VerifierKey, Arc<dyn IdentityAssertionPort>> = HashMap::new();
    for issuer in issuers {
        for audience in &audiences {
            let verifier = verifier_for(
                issuer,
                config.issuer_jwks.get(issuer).map(PathBuf::as_path),
                audience,
                &mut discovery,
                declarations,
            )?;
            verifiers.insert((issuer.to_owned(), audience.clone()), verifier);
        }
    }
    Ok(verifiers)
}

/// The `iss` claim of a compact JWT, UNVERIFIED. It only selects one of the configured
/// verifiers; nothing it says is believed until that verifier has checked the token.
pub(crate) fn unverified_issuer(token: &str) -> Option<String> {
    let mut parts = token.split('.');
    let (_header, payload, _signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    claims.get("iss")?.as_str().map(str::to_owned)
}

struct PeerAuthenticator {
    config: Arc<A2aHostConfig>,
    verifiers: HashMap<VerifierKey, Arc<dyn IdentityAssertionPort>>,
}

impl PeerAuthenticator {
    /// The audience a bearer for `alias` must carry; `None` when the alias is not exposed,
    /// so no bearer can be authenticated there (401, no row). A certificate needs no
    /// audience and is never asked for one.
    fn audience_for(&self, alias: &str) -> Option<String> {
        self.config.audience_for(alias)
    }

    fn by_certificate(&self, der: &[u8]) -> Result<String, AuthFailure> {
        let presented = PeerCertFingerprint::from_cert_der(der);
        self.config
            .peers
            .iter()
            .find(|peer| {
                matches!(&peer.credential, A2aCredential::Mtls { fingerprint } if *fingerprint == presented)
            })
            .map(|peer| peer.name.clone())
            .ok_or(AuthFailure::NotAdmitted)
    }

    async fn by_bearer(&self, alias: &str, token: &str) -> Result<String, AuthFailure> {
        let issuer = unverified_issuer(token).ok_or(AuthFailure::Malformed)?;
        // No audience means no bearer can be verified here; the token is still unverified, so
        // this is a rejection, never an admission verdict (`identity_not_admitted` is reserved
        // for credentials that verified).
        let audience = self.audience_for(alias).ok_or(AuthFailure::Rejected)?;
        let verifier = self
            .verifiers
            .get(&(issuer.clone(), audience))
            .cloned()
            .ok_or(AuthFailure::Rejected)?;
        let token = token.to_owned();
        // Verification may wait on a key refresh: off the async workers, and bounded.
        let principal = tokio::time::timeout(
            VERIFY_BOUND,
            tokio::task::spawn_blocking(move || verifier.verify(&token)),
        )
        .await
        .map_err(|_| AuthFailure::Rejected)?
        .map_err(|_| AuthFailure::Rejected)?
        .map_err(|_| AuthFailure::Rejected)?;
        if principal.issuer != issuer {
            return Err(AuthFailure::Rejected);
        }
        self.config
            .peers
            .iter()
            .find(|peer| {
                matches!(
                    &peer.credential,
                    A2aCredential::Bearer { issuer, subject }
                        if *issuer == principal.issuer && *subject == principal.subject
                )
            })
            .map(|peer| peer.name.clone())
            .ok_or(AuthFailure::NotAdmitted)
    }
}

#[async_trait]
impl Authenticator for PeerAuthenticator {
    async fn authenticate(
        &self,
        alias: &str,
        bearer: Option<&str>,
        client_cert_der: Option<&[u8]>,
    ) -> Result<String, AuthFailure> {
        match (bearer, client_cert_der) {
            (None, Some(der)) => self.by_certificate(der),
            (Some(token), None) => self.by_bearer(alias, token).await,
            (None, None) => Err(AuthFailure::Missing),
            (Some(_), Some(_)) => Err(AuthFailure::Malformed),
        }
    }
}

// -------------------------------------------------------------------- backend

/// The four methods over the authority. Consent comes first in every one; the registry is
/// only reached with the [`Authorized`] it returns.
struct Backend {
    authority: Arc<A2aAuthority>,
    /// How often a blocking send re-reads its word.
    recheck: Duration,
    /// Held for a blocking send before minting the task.
    blocking_slots: HashMap<String, Arc<Semaphore>>,
    wait: Duration,
    log: Arc<maos_iac::TransparencyLogAdapter>,
}

impl Backend {
    fn new(
        authority: Arc<A2aAuthority>,
        log: Arc<maos_iac::TransparencyLogAdapter>,
        wait_override: Option<Duration>,
    ) -> Self {
        let limits = authority.config().limits;
        let blocking_slots = authority
            .config()
            .peers
            .iter()
            .map(|peer| {
                (
                    peer.name.clone(),
                    Arc::new(Semaphore::new(limits.peer_blocking as usize)),
                )
            })
            .collect();
        Self {
            recheck: Duration::from_millis(authority.config().blocking_recheck_ms),
            authority,
            blocking_slots,
            wait: wait_override.unwrap_or(Duration::from_secs(limits.blocking_wait_secs)),
            log,
        }
    }

    async fn authorize(
        &self,
        ctx: &CallContext,
        alias: &str,
        intent: &str,
    ) -> Result<Authorized, A2aError> {
        // `A2aAuthority::authorize` is an `async fn` of `maos-a2a-core`, so it cannot move to
        // the blocking pool. A denial appends its rupture row synchronously on this worker:
        // one small append, bounded by the per-peer rate limit; a panic there ends only this
        // connection's task.
        self.authority
            .authorize(&ctx.peer, alias, intent)
            .await
            .map_err(refusal_error)
    }

    /// Run a registry call (it may journal or read the audit trail) off the async workers.
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&A2aAuthority) -> T + Send + 'static,
    ) -> Result<T, A2aError> {
        let authority = Arc::clone(&self.authority);
        tokio::task::spawn_blocking(move || work(&authority))
            .await
            .map_err(|_| A2aError::Internal)
    }

    /// The word of one task the peer owns.
    async fn word(&self, task_id: &str) -> Result<Outside, A2aError> {
        let task_id = task_id.to_owned();
        self.blocking(move |authority| authority.word(&task_id))
            .await?
            .map_err(|_| A2aError::Internal)
    }

    /// The record of one task the peer owns with its word, the word read first.
    async fn told(&self, task_id: &str) -> Result<(TaskRecord, Outside), A2aError> {
        let task_id = task_id.to_owned();
        self.blocking(move |authority| authority.told(&task_id))
            .await?
            .map_err(|_| A2aError::Internal)
    }

    async fn served(
        &self,
        ctx: &CallContext,
        record: TaskRecord,
        include_artifacts: bool,
    ) -> Result<Task, A2aError> {
        // The record passed in was read before the word, to authorize: the one served is read after it.
        let (record, outside) = self.told(&record.task_id).await?;
        Ok(a2a_view::task_view(
            &record,
            &outside,
            include_artifacts,
            describes(ctx),
        ))
    }

    async fn sent(&self, auth: &Authorized, task_id: &str) -> Result<TaskRecord, A2aError> {
        let (auth, task_id) = (auth.clone(), task_id.to_owned());
        self.blocking(move |authority| authority.sent_task(&auth, &task_id))
            .await?
            .map_err(|_| A2aError::Internal)?
            .ok_or(A2aError::TaskNotFound)
    }
}

/// Whether the request activated the extension whose metadata says what holds a task.
fn describes(ctx: &CallContext) -> bool {
    ctx.extensions
        .iter()
        .any(|uri| uri == a2a_view::NEEDS_OPERATOR_EXTENSION)
}

fn refusal_error(refusal: AuthorityRefusal) -> A2aError {
    use maos_a2a_core::ConsentRefusalKind as Kind;
    match refusal {
        // A denial whose rupture row could not be written is not answered as a denial.
        AuthorityRefusal::Consent(Kind::RuptureFailed) => A2aError::Internal,
        AuthorityRefusal::WrongIntent | AuthorityRefusal::StoreUnavailable => A2aError::Internal,
        _ => A2aError::PermissionDenied,
    }
}

pub(crate) fn accept_error(error: &AcceptError) -> A2aError {
    match error {
        AcceptError::QueueFull { .. } => A2aError::RateLimited,
        // The same `messageId` with another body: the peer's mistake, not the Host's (Story 43.3).
        AcceptError::Conflict => A2aError::InvalidParams,
        _ => A2aError::Internal,
    }
}

#[async_trait]
impl A2aBackend for Backend {
    async fn send_message(
        &self,
        ctx: &CallContext,
        alias: &str,
        req: SendRequest,
    ) -> Result<Task, A2aError> {
        let auth = self.authorize(ctx, alias, INTENT_SEND).await?;
        let permit = if req.return_immediately {
            None
        } else {
            let permit = self
                .blocking_slots
                .get(&ctx.peer)
                .and_then(|slots| Arc::clone(slots).try_acquire_owned().ok())
                .ok_or(A2aError::RateLimited)?;
            Some(permit)
        };
        let text = req.text();
        let message_id = req.message_id.clone();
        let accepted = {
            let auth = auth.clone();
            self.blocking(move |authority| authority.send_message(&auth, &text, Some(&message_id)))
                .await?
                .map_err(|_| A2aError::Internal)?
                .map_err(|e| accept_error(&e))?
        };
        let mut record = self.sent(&auth, &accepted.task_id).await?;
        if permit.is_some() {
            // A blocking send answers at a terminal or interrupted word, or at a task queued behind a held Spirit. A
            // hold raises no completion, so the word is also re-read on a timer.
            let waited = tokio::time::timeout(self.wait, async {
                let changed = self.authority.peer_completed().notified();
                tokio::pin!(changed);
                loop {
                    changed.as_mut().enable();
                    let latest = self.sent(&auth, &accepted.task_id).await?;
                    if a2a_view::answers_now(&self.word(&latest.task_id).await?) {
                        return Ok::<_, A2aError>(latest);
                    }
                    tokio::select! {
                        () = changed.as_mut() => {
                            changed.set(self.authority.peer_completed().notified());
                        }
                        () = tokio::time::sleep(self.recheck) => {}
                    }
                }
            })
            .await;
            // At the bound the answer is the task in its current state.
            record = match waited {
                Ok(latest) => latest?,
                Err(_) => {
                    let latest = self.sent(&auth, &accepted.task_id).await?;
                    if !a2a_view::answers_now(&self.word(&latest.task_id).await?) {
                        let log = Arc::clone(&self.log);
                        let payload =
                            serde_json::json!({"task_id": latest.task_id, "peer": ctx.peer});
                        tokio::task::spawn_blocking(move || {
                            log.try_append_telemetry_event(
                                "a2a.send.blocking_bound",
                                None,
                                payload.to_string().as_bytes(),
                            )
                        })
                        .await
                        .map_err(|_| A2aError::Internal)?
                        .map_err(|_| A2aError::Internal)?;
                    }
                    latest
                }
            };
        }
        drop(permit);
        self.authority.acknowledged(&accepted.task_id);
        self.served(ctx, record, true).await
    }

    async fn get_task(
        &self,
        ctx: &CallContext,
        alias: &str,
        req: GetTaskRequest,
    ) -> Result<Task, A2aError> {
        let auth = self.authorize(ctx, alias, INTENT_READ).await?;
        let record = self
            .blocking(move |authority| authority.get_task(&auth, &req.id))
            .await?
            .map_err(|_| A2aError::Internal)?
            .ok_or(A2aError::TaskNotFound)?;
        self.served(ctx, record, true).await
    }

    async fn list_tasks(
        &self,
        ctx: &CallContext,
        alias: &str,
        req: ListTasksRequest,
    ) -> Result<TaskPage, A2aError> {
        let auth = self.authorize(ctx, alias, INTENT_READ).await?;
        let records = self
            .blocking(move |authority| {
                authority
                    .list_tasks(&auth)?
                    .into_iter()
                    .map(|record| authority.told(&record.task_id))
                    .collect::<Result<Vec<_>, AuthorityRefusal>>()
            })
            .await?
            .map_err(|_| A2aError::Internal)?;
        a2a_view::page(&records, &req, describes(ctx))
    }

    async fn cancel_task(
        &self,
        ctx: &CallContext,
        alias: &str,
        id: String,
    ) -> Result<Task, A2aError> {
        let auth = self.authorize(ctx, alias, INTENT_CANCEL).await?;
        let outcome = self
            .blocking(move |authority| authority.cancel_task(&auth, &id))
            .await?
            .map_err(|_| A2aError::Internal)?;
        Err(match outcome {
            CancelOutcome::NotCancelable => A2aError::TaskNotCancelable,
            CancelOutcome::NotFound => A2aError::TaskNotFound,
        })
    }
}
