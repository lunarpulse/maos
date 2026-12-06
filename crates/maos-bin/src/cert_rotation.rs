//! Story 14-2a — the production wiring of the peer-certificate rotation
//! trigger: the real deadline, and the operator's read seam.
//!
//! Both live in the LIBRARY rather than in `main.rs`, on this crate's own
//! doctrine (see `lib.rs`): a private item of the binary crate cannot be named
//! from `crates/maos-bin/tests/`, and an in-`src` test module is budget-charged
//! and CI-invisible. The runtime gate leg for this story has to drive these two
//! types, not a re-implementation of them.
//!
//! ⚠ **`MAOS_ONE_SHOT` CANNOT CARRY A ROTATION VERB, AND A DEV WHO DOES NOT
//! READ THIS WILL WRITE ONE AND ITS TEST WILL PASS.** Every `maosctl` verb that
//! performs a runtime action — `posture`, `halt resolve`, `pause`, `resume`,
//! `revoke-token`, `forget`, `legal-hold`, `spirit upgrade`, `governance admit`
//! — spawns a FRESH `maos` child process configured by `MAOS_ONE_SHOT`
//! (`crates/maos-cli/src/subcommands.rs:1434-1460`, `:1522-1536`, `:1592`,
//! `:1615-1641`, `:1698-1715`, `:1842`; arm table `main.rs:4896`). Exactly one
//! subcommand reaches a RUNNING daemon — `maosctl spirit inspect --sandbox`
//! (`subcommands.rs:1886` → `fetch_live_sandbox_report` `:1930`) — and it is a
//! GET. A fresh process cannot mutate the running daemon's in-memory
//! `InMemoryTofuPinStore`: it would build its own, rotate that, exit, and leave
//! the live mesh untouched while its own test asserted on the child's state.
//! That is why the WRITE path here is a signed cohort-manifest reissue over the
//! live A2A wire, and why the only thing this operator surface adds is a GET.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_cohort::rotation::RotationGraceTimer;
use maos_cohort::CohortManifestState;
use maos_control::{
    CohortConvergenceSource, CohortSelfIdentitySource, PeerVersionRow, PeerVersionStatus,
    RotationWindowRow, RotationWindowSource, RotationWindowStatus, SelfIdentityRow,
    SelfIdentityStatus,
};

/// The real `T_grace` deadline: a spawned task that sleeps and then performs
/// the terminal transition.
///
/// Modelled on `PostSwapMonitor::spawn`
/// (`crates/maos-kernel-core/src/hot_swap/post_swap_monitor.rs:38-105`) — the
/// shipped deadline-then-terminal-action shape — and on
/// `FailClosedReconciler`'s semantics (`crates/maos-pdp/src/reconcile.rs:230-300`),
/// the only other operator-visible TTL in the tree that REVERTS a widened trust
/// set rather than merely reporting on it. The window closes on ELAPSED TIME,
/// never on the next frame: a widened trust set that waits for traffic to narrow
/// it is a widened trust set with no expiry.
///
/// The task is deliberately detached. The transition it performs is a
/// promote-and-retire on a process-local in-memory store, so a process that
/// exits before the deadline has already narrowed its trust set to whatever the
/// operator TOML says — a restart is the involuntary revert documented in
/// `RELEASE-HOLDS.md`, not a leak of the window.
pub struct TokioGraceTimer;

impl RotationGraceTimer for TokioGraceTimer {
    fn schedule(&self, grace: Duration, on_expiry: Box<dyn FnOnce() + Send>) {
        tokio::spawn(async move {
            tokio::time::sleep(grace).await;
            on_expiry();
        });
    }
}

/// The operator READ seam over the live open-window set (AC1.5).
///
/// Holds the SAME `Arc<CohortManifestState>` the signed reissue path writes
/// through, so the read and the write are one seam with two consumers rather
/// than two mechanisms: `install_cert_rotation` fills the state's set-once
/// control, and this type reads it. It is bound into
/// `maos_control::OperatorHttpServer` ~7,900 lines BEFORE the transport exists,
/// which is exactly why the control is a `OnceLock` and not a constructor
/// argument.
pub struct CohortRotationWindows {
    state: Arc<CohortManifestState>,
}

impl CohortRotationWindows {
    pub fn new(state: Arc<CohortManifestState>) -> Self {
        Self { state }
    }
}

impl RotationWindowSource for CohortRotationWindows {
    fn open_rotation_windows(&self) -> Option<RotationWindowStatus> {
        match self.state.rotation_status() {
            Ok(None) => None,
            Ok(Some(windows)) => Some(RotationWindowStatus::Healthy(
                windows
                    .into_iter()
                    .map(|window| RotationWindowRow {
                        peer: window.peer,
                        retiring: window.retiring,
                        next: window.next,
                        declared: window.declared,
                        state: window.state.to_string(),
                        manifest_version: window.manifest_version,
                        opened_at_secs: window.opened_at_secs,
                    })
                    .collect(),
            )),
            Err(error) => Some(RotationWindowStatus::Unhealthy {
                detail: error.to_string(),
            }),
        }
    }
}

/// Story 14-2b / AC3 — the operator READ seam over retained peer manifest
/// versions.
///
/// Holds the SAME `Arc<CohortManifestState>` the `Pull` receive arm writes
/// through, for the same reason [`CohortRotationWindows`] does: one seam with
/// two consumers, never two mechanisms. It lives in the LIBRARY and not in
/// `main.rs` so the gate leg can drive the real type.
///
/// It carries NO cohort type across the `maos-control` boundary: the mapping
/// from `PeerConvergence` to [`PeerVersionRow`] happens HERE, in the crate that
/// already depends on both.
pub struct CohortPeerVersions {
    state: Arc<CohortManifestState>,
}

impl CohortPeerVersions {
    pub fn new(state: Arc<CohortManifestState>) -> Self {
        Self { state }
    }
}

impl CohortConvergenceSource for CohortPeerVersions {
    fn peer_manifest_versions(&self) -> Option<PeerVersionStatus> {
        if !self.state.convergence_observer_ready() {
            return None;
        }
        // NEVER `unwrap_or_default()` here. A poisoned or unreadable state
        // would then render as an empty list, and an empty list is exactly the
        // shape an operator must be able to trust means "nothing declared".
        match self.state.peer_convergence() {
            Ok(records) => Some(PeerVersionStatus::Healthy(
                records
                    .into_iter()
                    .map(|record| PeerVersionRow {
                        valid: record.is_valid(),
                        peer: record.peer,
                        declared_version: record.declared_version,
                        declared_hash: record.declared_hash,
                        observed_at_secs: record.observed_at_secs,
                        state: record.state.to_string(),
                    })
                    .collect(),
            )),
            Err(error) => Some(PeerVersionStatus::Unhealthy {
                detail: error.to_string(),
            }),
        }
    }
}

/// Story 14-2c — live local certificate identity plus mesh reachability.
pub struct CohortSelfIdentity {
    state: Arc<CohortManifestState>,
    pull_health: Arc<Mutex<BTreeMap<String, String>>>,
}

impl CohortSelfIdentity {
    pub fn new(
        state: Arc<CohortManifestState>,
        pull_health: Arc<Mutex<BTreeMap<String, String>>>,
    ) -> Self {
        Self { state, pull_health }
    }
}

impl CohortSelfIdentitySource for CohortSelfIdentity {
    fn self_identity(&self) -> Option<SelfIdentityStatus> {
        let manifest = match self.state.manifest() {
            Ok(manifest) => manifest,
            Err(error) => {
                return Some(SelfIdentityStatus::Unhealthy {
                    detail: error.to_string(),
                });
            }
        };
        let convergence = match self.state.peer_convergence() {
            Ok(convergence) => convergence,
            Err(error) => {
                return Some(SelfIdentityStatus::Unhealthy {
                    detail: error.to_string(),
                });
            }
        };
        let last_pull_errors = match self.pull_health.lock() {
            Ok(errors) => errors.clone(),
            Err(_) => {
                return Some(SelfIdentityStatus::Unhealthy {
                    detail: "cohort pull-health lock poisoned".into(),
                });
            }
        };
        let local_host = self.state.local_host().as_str();
        let declared = manifest
            .members
            .iter()
            .find(|member| member.host_id == local_host)
            .and_then(|member| maos_a2a_core::PeerCertFingerprint::parse(&member.fingerprint));
        let serving = self.state.local_leaf_fingerprint();
        let peers_observed = convergence
            .into_iter()
            .filter(|record| record.is_valid())
            .count();
        // Local receipt time per configured peer: only a manifest artifact
        // this process applied or confirmed moves it (never a Pull ACK, never
        // the peer's own report).
        let artifact_receipt_clock_secs: BTreeMap<String, Option<u64>> = manifest
            .members
            .iter()
            .filter(|member| member.host_id != local_host)
            .map(|member| {
                (
                    member.host_id.clone(),
                    self.state
                        .artifact_receipt_secs(&maos_spirit_abi::identity::HostId(
                            member.host_id.clone(),
                        )),
                )
            })
            .collect();
        let peers_total = artifact_receipt_clock_secs.len();
        let verdict = match (&declared, &serving) {
            (Some(declared), Some(serving)) if declared != serving => "diverged",
            // Agreement additionally requires no CURRENT pull failure: a
            // convergence record stays valid until its signed lease expires,
            // so during a partition the table can still read "fully observed"
            // while every renewal pull fails. "agree" must not be claimable
            // from stale observations (14-2c review finding).
            (Some(_), Some(_)) if peers_observed == peers_total && last_pull_errors.is_empty() => {
                "agree"
            }
            _ => "unconfirmable",
        };
        Some(SelfIdentityStatus::Healthy(SelfIdentityRow {
            declared: declared.map(|fingerprint| fingerprint.short()),
            serving: serving.map(|fingerprint| fingerprint.short()),
            verdict: verdict.into(),
            peers_observed,
            peers_total,
            last_pull_errors,
            admission_phase: self.state.phase().as_str().into(),
            artifact_receipt_clock_secs,
        }))
    }
}

// ── Story 23.7 (R3) — the production daemon cutover ─────────────────────────
//
// Everything below is composition, not policy: the admission phase, the
// comparator, the courier schedule, the identity cell and the refusal digest
// each live in their owning crate. This module only (1) loads the local
// identity ONCE and checks it, (2) reconciles a moved declaration against the
// files on disk off the manifest guard, (3) drives the bounded courier over
// slot-bound TCP routes, and (4) flushes the bounded refusal digest.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use maos_a2a_core::PeerId;
use maos_a2a_tcp::config::PeerSanMode;
use maos_a2a_tcp::transport::{RefusalClass, RefusalEvent, RefusalSide, RefusalSink};
use maos_a2a_tcp::{PreparedIdentity, SanPolicy, TcpA2AConfig, TcpA2ATransport};
use maos_cohort::audit::{CohortTransparencyLogSink, PeerIdentityRefusalDigest};
use maos_cohort::rotation_courier::{CourierJob, CourierKind, JobOutcome, RotationCourier};
use maos_cohort::{CohortDigestDistributor, CohortDistributor, DigestSummary};
use maos_spirit_abi::identity::HostId;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

/// Own-leaf SAN policy from the validated config. `Off` is the flat default.
pub fn san_policy(tcp: &TcpA2AConfig) -> Result<SanPolicy, String> {
    tcp.validate_peer_san().map_err(|error| error.to_string())?;
    match tcp.peer_san {
        PeerSanMode::Off => Ok(SanPolicy::Off),
        PeerSanMode::Required => {
            SanPolicy::required(tcp.peer_trust_domain.as_deref().unwrap_or(""))
                .map_err(|error| error.to_string())
        }
    }
}

/// Refuse an identity whose leaf does not carry exactly this host's SPIFFE
/// subject when `peer_san = "required"`. A no-op under `Off`.
pub fn check_own_san(
    san: &SanPolicy,
    prepared: &PreparedIdentity,
    local_host: &str,
) -> Result<(), String> {
    let SanPolicy::Required(domain) = san else {
        return Ok(());
    };
    let leaf = prepared
        .chain()
        .first()
        .ok_or_else(|| "own identity chain is empty".to_string())?;
    maos_a2a_tcp::san::leaf_names_peer(leaf.as_ref(), domain, local_host)
        .map_err(|error| format!("own certificate SAN refused: {error}"))
}

/// Load the PEM chain and key ONCE (blocking file I/O) and check the SAN. The
/// returned identity is the one object boot check (c), TLS and self-identity
/// all use; nothing re-reads the files after this.
pub async fn load_boot_identity(
    tcp: &TcpA2AConfig,
    san: &SanPolicy,
    local_host: &str,
) -> Result<PreparedIdentity, Box<dyn std::error::Error>> {
    let cert = tcp.own_cert_chain.clone();
    let key = tcp.own_private_key.clone();
    let prepared =
        tokio::task::spawn_blocking(move || PreparedIdentity::from_pem_files(&cert, &key))
            .await
            .map_err(|error| format!("boot identity load task failed: {error}"))??;
    check_own_san(san, &prepared, local_host)?;
    Ok(prepared)
}

/// What the last reconciliation pass decided. Never a publication unless
/// `Published`; every other value leaves the serving identity unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileOutcome {
    /// Nothing is declared that differs from what is served.
    Idle,
    /// The declared leaf is not on disk yet (the files still hold the serving
    /// leaf). Re-evaluated on the next confirmation tick or declaration move.
    Pending {
        instance: u64,
    },
    /// The files hold a third leaf: neither the serving nor the declared one.
    ThirdLeaf {
        instance: u64,
    },
    /// The files cannot be turned into a usable identity.
    Unusable {
        instance: u64,
        detail: String,
    },
    /// The authorized publication was refused at the guard or the exchange.
    Refused {
        instance: u64,
        detail: String,
    },
    Published {
        instance: u64,
    },
}

/// Reconciles a moved local declaration against the identity files.
///
/// One pending candidate at a time: duplicate wakes coalesce into one stored
/// `Notify` permit, so a wake that lands during a pass still triggers the next
/// pass and the confirmation-tick recheck is never dropped. Preparation runs off
/// the manifest guard; the guarded section is synchronous.
pub struct LocalLeafReconciler {
    state: Arc<CohortManifestState>,
    transport: Arc<TcpA2ATransport>,
    cert_chain: PathBuf,
    private_key: PathBuf,
    san: SanPolicy,
    local_host: String,
    wake: tokio::sync::Notify,
    seen_instance: Mutex<Option<u64>>,
    last: Mutex<ReconcileOutcome>,
}

impl LocalLeafReconciler {
    pub fn new(
        state: Arc<CohortManifestState>,
        transport: Arc<TcpA2ATransport>,
        tcp: &TcpA2AConfig,
        san: SanPolicy,
    ) -> Self {
        let local_host = state.local_host().as_str().to_string();
        Self {
            state,
            transport,
            cert_chain: tcp.own_cert_chain.clone(),
            private_key: tcp.own_private_key.clone(),
            san,
            local_host,
            wake: tokio::sync::Notify::new(),
            seen_instance: Mutex::new(None),
            last: Mutex::new(ReconcileOutcome::Idle),
        }
    }

    pub fn last_outcome(&self) -> ReconcileOutcome {
        self.last
            .lock()
            .map(|outcome| outcome.clone())
            .unwrap_or(ReconcileOutcome::Idle)
    }

    /// Called from the existing 10 ms service tick: wakes the reconciler only
    /// when the declared instance ACTUALLY moved (a cheap read of the state).
    pub fn observe_declaration(&self) {
        let declared = self.state.local_declaration().map(|d| d.instance);
        let Ok(mut seen) = self.seen_instance.lock() else {
            return;
        };
        if *seen != declared {
            *seen = declared;
            if declared.is_some() {
                self.wake.notify_one();
            }
        }
    }

    /// Called from the existing confirmation tick: while diverged, recheck the
    /// files so late-correct files need neither a restart nor another reissue.
    pub fn confirmation_tick(&self) {
        if self.state.local_declaration().is_some() {
            self.wake.notify_one();
        }
    }

    /// The reconciler task: one pass per stored wake.
    pub async fn run(self: Arc<Self>, cancel: CancellationToken) {
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                _ = self.wake.notified() => {}
            }
            let outcome = self.reconcile_once().await;
            if let Ok(mut last) = self.last.lock() {
                if *last != outcome {
                    eprintln!("cohort local leaf reconciliation: {outcome:?}");
                }
                *last = outcome;
            }
        }
    }

    async fn reconcile_once(&self) -> ReconcileOutcome {
        let Some(declaration) = self.state.local_declaration() else {
            return ReconcileOutcome::Idle;
        };
        let instance = declaration.instance;
        let Some(serving) = self.transport.current_identity() else {
            return ReconcileOutcome::Refused {
                instance,
                detail: "identity cell unavailable".into(),
            };
        };
        if *serving.leaf_fingerprint() == declaration.fingerprint {
            return ReconcileOutcome::Idle;
        }
        let cert = self.cert_chain.clone();
        let key = self.private_key.clone();
        // Only the transport can mint a runtime-validated identity: it checks the
        // key against the leaf, both key usages and the SPIFFE SAN against its
        // own `local_peer_id`, over exactly the bytes it loaded.
        let transport = Arc::clone(&self.transport);
        let prepared = match tokio::task::spawn_blocking(move || {
            transport.prepare_identity_from_pem(&cert, &key)
        })
        .await
        {
            Ok(Ok(prepared)) => prepared,
            Ok(Err(error)) => {
                return ReconcileOutcome::Unusable {
                    instance,
                    detail: error.to_string(),
                }
            }
            Err(error) => {
                return ReconcileOutcome::Unusable {
                    instance,
                    detail: format!("prepare task failed: {error}"),
                }
            }
        };
        if prepared.leaf_fingerprint() == serving.leaf_fingerprint() {
            return ReconcileOutcome::Pending { instance };
        }
        if *prepared.leaf_fingerprint() != declaration.fingerprint {
            return ReconcileOutcome::ThirdLeaf { instance };
        }
        if let Err(detail) = check_own_san(&self.san, &prepared, &self.local_host) {
            return ReconcileOutcome::Unusable { instance, detail };
        }
        match self.publish_sync(&declaration, prepared) {
            Ok(displaced) => {
                // Destroying the displaced key material happens here, after
                // the manifest guard was released.
                drop(displaced);
                ReconcileOutcome::Published { instance }
            }
            Err(detail) => ReconcileOutcome::Refused { instance, detail },
        }
    }

    /// The guarded section. No await, I/O, TLS construction or key destruction:
    /// the guard re-checks Ready, the durable floor, host, instance and exact
    /// fingerprint, and the single exchange consumes the state-minted permit.
    fn publish_sync(
        &self,
        declaration: &maos_cohort::LocalDeclaration,
        prepared: PreparedIdentity,
    ) -> Result<maos_a2a_tcp::transport::DisplacedIdentity, String> {
        let leaf = maos_cohort::PreparedLocalLeaf {
            fingerprint: prepared.leaf_fingerprint().clone(),
            instance: declaration.instance,
            prepared_generation: prepared.prepared_generation(),
        };
        // The guard (cache lock, ticket) lives only inside this block; the
        // displaced identity on success, and the refused or failed exchange on
        // error, are only handled after it is released, so no key material is
        // destroyed under the manifest guard.
        let exchanged = {
            let mut guard = self
                .state
                .begin_local_publication(&leaf)
                .map_err(|error| error.to_string())?;
            let permit = guard.permit();
            let exchanged = self.transport.publish_identity(permit, prepared);
            drop(guard);
            exchanged
        };
        exchanged.map_err(|error| error.to_string())
    }
}

/// Adapts the transport's typed refusal events onto the bounded ledger digest.
/// Inline and non-blocking: `record` only bumps fixed counters.
pub struct RefusalDigestAdapter {
    digest: Arc<PeerIdentityRefusalDigest>,
}

impl RefusalSink for RefusalDigestAdapter {
    fn record(&self, event: &RefusalEvent) {
        use maos_cohort::audit::{RefusalAttribution, RefusalClass as DigestClass};
        debug_assert_eq!(event.side, RefusalSide::Listen);
        let attribution = match (&event.name, event.authenticated) {
            (None, _) => RefusalAttribution::Unknown,
            (Some(_), true) => RefusalAttribution::Authenticated,
            (Some(_), false) => RefusalAttribution::Claimed,
        };
        let class = match event.class {
            RefusalClass::CertPostGraceReject => DigestClass::PostGrace,
            _ => DigestClass::Unverified,
        };
        self.digest
            .record(event.name.as_deref(), attribution, class);
    }
}

/// One bounded digest writer, outside the listener and the handshake path.
///
/// The ledger digest self-gates at one attempt per minute and charges bytes
/// before append; this wrapper adds only the scheduling around its blocking
/// SQLite insert: it polls at most once per second from the existing service
/// tick, never overlaps two flushes, and runs the insert off the async worker.
pub struct RefusalDigestWriter {
    digest: Arc<PeerIdentityRefusalDigest>,
    sink: Arc<CohortTransparencyLogSink>,
    in_flight: Arc<AtomicBool>,
    last_poll: Mutex<Option<Instant>>,
}

const DIGEST_POLL_INTERVAL: Duration = Duration::from_secs(1);

impl RefusalDigestWriter {
    pub fn new<'a>(
        configured_names: impl IntoIterator<Item = &'a str>,
        log: &Arc<maos_iac::TransparencyLogAdapter>,
    ) -> Self {
        Self {
            digest: Arc::new(PeerIdentityRefusalDigest::new(configured_names, log)),
            sink: Arc::new(CohortTransparencyLogSink::new(Arc::clone(log))),
            in_flight: Arc::new(AtomicBool::new(false)),
            last_poll: Mutex::new(None),
        }
    }

    /// The listener-side recording handle.
    pub fn refusal_sink(&self) -> Arc<dyn RefusalSink> {
        Arc::new(RefusalDigestAdapter {
            digest: Arc::clone(&self.digest),
        })
    }

    /// The shared ledger sink, also the apply-audit sink the state needs.
    pub fn ledger_sink(&self) -> Arc<CohortTransparencyLogSink> {
        Arc::clone(&self.sink)
    }

    /// Existing-tick hook. Cheap when not due.
    pub fn tick(&self) {
        let now = Instant::now();
        {
            let Ok(mut last) = self.last_poll.lock() else {
                return;
            };
            if last.is_some_and(|previous| now.duration_since(previous) < DIGEST_POLL_INTERVAL) {
                return;
            }
            *last = Some(now);
        }
        self.spawn_flush();
    }

    fn spawn_flush(&self) -> Option<tokio::task::JoinHandle<()>> {
        if self.in_flight.swap(true, Ordering::AcqRel) {
            return None;
        }
        let digest = Arc::clone(&self.digest);
        let sink = Arc::clone(&self.sink);
        let in_flight = Arc::clone(&self.in_flight);
        Some(tokio::task::spawn_blocking(move || {
            let _attempted = digest.flush_due(&*sink);
            in_flight.store(false, Ordering::Release);
        }))
    }

    /// Shutdown flush: the same self-gated `flush_due` (so no extra attempt
    /// inside the minute); unreached counts are discarded.
    pub async fn shutdown(&self) {
        while self.in_flight.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        if let Some(handle) = self.spawn_flush() {
            let _joined = handle.await;
        }
    }
}

/// The bounded courier over slot-bound TCP routes.
///
/// Every job: `authorize_dispatch` immediately before the job-specific route,
/// a transport `CourierSlot` for the peer, then the exact frame the
/// distributor built for that job, all under `timeout_at(job.deadline())`.
/// A peer or build failure ends only that job: it is finished with a typed
/// outcome and the worker keeps serving every other peer.
pub struct CourierDriver {
    state: Arc<CohortManifestState>,
    transport: Arc<TcpA2ATransport>,
    distributor: Arc<CohortDistributor>,
    pull_peers: Vec<HostId>,
    pull_health: Arc<Mutex<BTreeMap<String, String>>>,
    /// Unix seconds at which each peer's health error was recorded, so that a
    /// LATER locally received artifact from that peer (never an ACK) clears it.
    error_at: Mutex<BTreeMap<String, u64>>,
    next_receipt_check: Mutex<Option<Instant>>,
}

impl CourierDriver {
    pub fn new(
        state: Arc<CohortManifestState>,
        transport: Arc<TcpA2ATransport>,
        distributor: Arc<CohortDistributor>,
        pull_peers: Vec<HostId>,
        pull_health: Arc<Mutex<BTreeMap<String, String>>>,
    ) -> Self {
        Self {
            state,
            transport,
            distributor,
            pull_peers,
            pull_health,
            error_at: Mutex::new(BTreeMap::new()),
            next_receipt_check: Mutex::new(None),
        }
    }

    /// Existing boot / confirmation sweep: one scheduled-Pull ticket per
    /// eligible configured peer; the courier bounds and coalesces them.
    pub fn sweep_pulls(&self) {
        let _report = self.state.courier().sweep(
            &self.pull_peers,
            CourierKind::ScheduledPull,
            &*self.state,
            Instant::now(),
        );
    }

    /// Existing 10 ms tick: admit any verified Pull the legacy queue still
    /// holds as a reverse Push, start what the courier allows and run each job
    /// as its own task. Never blocks and never returns an error.
    pub fn pump(self: &Arc<Self>, jobs: &mut JoinSet<()>) {
        if let Ok(peers) = self.state.take_pull_requests() {
            for peer in peers {
                if let Err(refusal) = self.state.courier().admit(
                    &peer,
                    CourierKind::ReversePush,
                    &*self.state,
                    Instant::now(),
                ) {
                    eprintln!(
                        "cohort courier refused a ReversePush ticket for {}: {refusal:?}",
                        peer.as_str()
                    );
                }
            }
        }
        let report = self
            .state
            .courier()
            .start_ready(&*self.state, Instant::now());
        for dropped in report.dropped {
            eprintln!(
                "cohort courier dropped a {:?} ticket for {}: {:?}",
                dropped.kind,
                dropped.peer.as_str(),
                dropped.reason
            );
        }
        for job in report.jobs {
            let driver = Arc::clone(self);
            jobs.spawn(async move { driver.run_job(job).await });
        }
    }

    async fn run_job(self: Arc<Self>, job: CourierJob) {
        let courier = self.state.courier();
        let job = match courier.authorize_dispatch(job, &*self.state, Instant::now()) {
            Ok(job) => job,
            Err(reason) => {
                eprintln!("cohort courier ticket not dispatched: {reason:?}");
                return;
            }
        };
        let peer_id = PeerId::new(job.peer().as_str());
        let slot = match self.transport.admission().try_acquire_courier(&peer_id) {
            Ok(slot) => slot,
            Err(refusal) => {
                eprintln!(
                    "cohort courier slot for {} refused: {refusal:?}",
                    job.peer().as_str()
                );
                courier.finish(job, JobOutcome::Cancelled, Instant::now());
                return;
            }
        };
        let courier_frame = match self.distributor.frame_for_job(&job) {
            Ok(frame) => frame,
            Err(error) => {
                self.note_failure(&job, &error.to_string());
                courier.finish(job, JobOutcome::Failed, Instant::now());
                return;
            }
        };
        let deadline = tokio::time::Instant::from_std(job.deadline());
        let start_refused = AtomicBool::new(false);
        let start_check = || {
            RotationCourier::check_dispatch(&job, &*self.state, Instant::now()).map_err(|reason| {
                start_refused.store(true, Ordering::Relaxed);
                maos_a2a_core::error::A2AError::TransportFailed(format!(
                    "courier ticket refused at physical start: {reason:?}"
                ))
            })
        };
        let routed = tokio::time::timeout_at(
            deadline,
            self.transport.route_courier_outbound(
                slot,
                courier_frame.frame,
                &courier_frame.peer,
                &start_check,
            ),
        )
        .await;
        let outcome = match routed {
            Ok(dial) => match dial.result {
                // A decoded generic ACK is NOT recovery success: for a Pull it
                // only says the peer admitted a reverse Push. Health clears only
                // on a locally received artifact (`refresh_receipts`).
                Ok(()) => JobOutcome::Delivered,
                Err(error)
                    if start_refused.load(Ordering::Relaxed)
                        || matches!(
                            error,
                            maos_a2a_core::error::A2AError::CohortAdmissionRefused { .. }
                        ) =>
                {
                    eprintln!("cohort courier ticket not started: {error}");
                    JobOutcome::Cancelled
                }
                Err(error) => {
                    self.note_failure(&job, &error.to_string());
                    JobOutcome::Failed
                }
            },
            Err(_elapsed) => {
                self.note_failure(&job, "courier deadline elapsed");
                JobOutcome::TimedOut
            }
        };
        // The slot moved into the route future and is released when it completes
        // or is cancelled by the deadline.
        courier.finish(job, outcome, Instant::now());
    }

    fn note_failure(&self, job: &CourierJob, error: &str) {
        let peer = job.peer().as_str();
        eprintln!("cohort courier {:?} for {peer} failed: {error}", job.kind());
        if matches!(job.kind(), CourierKind::ReversePush) {
            return;
        }
        if let Ok(mut health) = self.pull_health.lock() {
            health.insert(peer.to_string(), error.to_string());
        }
        if let Ok(mut at) = self.error_at.lock() {
            at.insert(peer.to_string(), unix_now_secs());
        }
    }

    /// Clear a peer's pull error once an artifact FROM that peer was applied or
    /// confirmed locally after the error was recorded. Polled at most once a
    /// second from the existing tick.
    pub fn refresh_receipts(&self) {
        let now = Instant::now();
        {
            let Ok(mut next) = self.next_receipt_check.lock() else {
                return;
            };
            if next.is_some_and(|due| now < due) {
                return;
            }
            *next = Some(now + Duration::from_secs(1));
        }
        let Ok(mut at) = self.error_at.lock() else {
            return;
        };
        let mut cleared = Vec::new();
        for (peer, recorded) in at.iter() {
            let received = self
                .state
                .artifact_receipt_secs(&HostId(peer.clone()))
                .is_some_and(|secs| secs >= *recorded);
            if received {
                cleared.push(peer.clone());
            }
        }
        if cleared.is_empty() {
            return;
        }
        if let Ok(mut health) = self.pull_health.lock() {
            for peer in &cleared {
                health.remove(peer);
            }
        }
        for peer in cleared {
            at.remove(&peer);
        }
    }
}

fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// Minimum spacing of failure log lines per destination.
pub const DIGEST_REPLY_FAILURE_LOG_INTERVAL: Duration = Duration::from_secs(60);
/// Destinations the failure log remembers; a full table drops the line, never grows.
const DIGEST_REPLY_FAILURE_LOG_DESTINATIONS: usize = 64;

/// At most one failure line per destination per [`DIGEST_REPLY_FAILURE_LOG_INTERVAL`], in a
/// table of bounded size. Time is passed in so the bound is testable without a clock.
#[derive(Default)]
pub struct FailureLog {
    last: BTreeMap<String, Instant>,
}

impl FailureLog {
    pub fn admit(&mut self, destination: &str, now: Instant) -> bool {
        self.last
            .retain(|_, at| now.saturating_duration_since(*at) < DIGEST_REPLY_FAILURE_LOG_INTERVAL);
        if self.last.contains_key(destination)
            || self.last.len() >= DIGEST_REPLY_FAILURE_LOG_DESTINATIONS
        {
            return false;
        }
        self.last.insert(destination.to_string(), now);
        true
    }
}

/// Services admitted digest replies OFF the daemon's single service loop. At most one pass is in
/// flight; each reply gets one attempt (abandoned, not requeued, on failure), so an unreachable
/// requester can neither stall the courier pump and confirmation sweep nor be redialed forever.
pub struct DigestReplyPump {
    busy: Arc<AtomicBool>,
    failures: Mutex<FailureLog>,
}

struct BusyRelease(Arc<AtomicBool>);

impl Drop for BusyRelease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Default for DigestReplyPump {
    fn default() -> Self {
        Self::new()
    }
}

impl DigestReplyPump {
    pub fn new() -> Self {
        Self {
            busy: Arc::new(AtomicBool::new(false)),
            failures: Mutex::new(FailureLog::default()),
        }
    }

    /// Never awaits: spawns one pass into `jobs` when a reply is owed and none is in flight.
    pub fn pump(
        self: &Arc<Self>,
        state: &CohortManifestState,
        distributor: &Arc<CohortDigestDistributor>,
        summary: &DigestSummary,
        jobs: &mut JoinSet<()>,
    ) {
        if !state.digest_replies_pending() {
            return;
        }
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let release = BusyRelease(Arc::clone(&self.busy));
        let this = Arc::clone(self);
        let distributor = Arc::clone(distributor);
        let summary = summary.clone();
        jobs.spawn(async move {
            let _release = release;
            match distributor.service_pending_replies_report(&summary).await {
                Ok(report) => {
                    for (destination, error) in report.failed {
                        let log = this
                            .failures
                            .lock()
                            .map(|mut log| log.admit(&destination, Instant::now()))
                            .unwrap_or(false);
                        if log {
                            eprintln!(
                                "cohort digest reply to {destination} abandoned after one attempt: {error}"
                            );
                        }
                    }
                }
                Err(error) => eprintln!("cohort digest reply service failed: {error}"),
            }
        });
    }
}

/// The existing daemon service loop (boot Pull, 10 ms tick, confirmation
/// sweep), now failure-isolated: no peer, audit or digest failure ends it.
pub struct DaemonService {
    pub state: Arc<CohortManifestState>,
    pub driver: Arc<CourierDriver>,
    pub reconciler: Arc<LocalLeafReconciler>,
    pub digest_writer: Arc<RefusalDigestWriter>,
    pub digest_distributor: Arc<CohortDigestDistributor>,
    pub digest_summary: DigestSummary,
}

impl DaemonService {
    pub async fn run(self, cancel: CancellationToken) -> Result<(), maos_cohort::CohortError> {
        let reconciler_cancel = cancel.child_token();
        let reconciler_task =
            tokio::spawn(Arc::clone(&self.reconciler).run(reconciler_cancel.clone()));
        let mut jobs: JoinSet<()> = JoinSet::new();
        let replies = Arc::new(DigestReplyPump::new());
        // Boot trigger: the same one-Pull-per-configured-peer sweep, through the
        // courier instead of an unbounded inline loop.
        self.driver.sweep_pulls();
        self.reconciler.observe_declaration();
        let mut interval = self
            .state
            .confirmation_interval()
            .unwrap_or(Duration::from_secs(60));
        let mut tick = tokio::time::interval(Duration::from_millis(10));
        let mut next_confirmation = tokio::time::Instant::now() + interval;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = tick.tick() => {
                    self.driver.pump(&mut jobs);
                    self.driver.refresh_receipts();
                    self.reconciler.observe_declaration();
                    self.digest_writer.tick();
                    replies.pump(&self.state, &self.digest_distributor, &self.digest_summary, &mut jobs);
                }
                Some(joined) = jobs.join_next(), if !jobs.is_empty() => {
                    if let Err(error) = joined {
                        eprintln!("cohort courier job task ended abnormally: {error}");
                    }
                }
                _ = tokio::time::sleep_until(next_confirmation) => {
                    self.driver.sweep_pulls();
                    self.reconciler.confirmation_tick();
                    match self.state.confirmation_interval() {
                        Ok(next) => interval = next,
                        Err(error) => eprintln!("cohort confirmation interval unavailable: {error}"),
                    }
                    next_confirmation = tokio::time::Instant::now() + interval;
                }
            }
        }
        reconciler_cancel.cancel();
        jobs.abort_all();
        while jobs.join_next().await.is_some() {}
        let _joined = reconciler_task.await;
        self.digest_writer.shutdown().await;
        Ok(())
    }
}

/// The re-pin door's phase gate over the cohort state: a decision needs a shared
/// admission ticket, which exists in `Ready` and `RepairOnly` only.
pub struct CohortRepinAdmission {
    state: Arc<CohortManifestState>,
}

impl CohortRepinAdmission {
    pub fn new(state: Arc<CohortManifestState>) -> Self {
        Self { state }
    }
}

impl crate::repin_door::RepinAdmission for CohortRepinAdmission {
    fn admit(&self, peer: &PeerId) -> Result<crate::repin_door::RepinTicket, String> {
        self.state
            .repin_permit(peer)
            .map(|permit| Box::new(permit) as crate::repin_door::RepinTicket)
            .map_err(|error| error.to_string())
    }
}
