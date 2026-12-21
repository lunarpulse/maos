//! Story 23-9 — Butler MCP execution: lanes, per-call scoped clients and the Director write
//! chain (S3, `maos-bin` wiring).
//!
//! In the library, not `main.rs`, so `crates/maos-bin/tests/` drives the production types.
//!
//! - **Lanes.** One process-wide [`Lane`] per server (calendar, slack, linear, figma): a
//!   dedicated `std::thread` worker fed by a channel of capacity 1; one job runs, none queue,
//!   and a second request is a typed [`LaneRefused::Busy`]. An RAII [`Lease`] is released only
//!   when the worker acks (the job body returned) or unwinds. A lane is [`LaneState::Open`],
//!   [`LaneState::Settling`] or [`LaneState::Quarantined`]; the last two refuse writes. The
//!   lease's `Drop` performs **no I/O**: after a worker panic it finalizes an open claim
//!   state-only, marks a pending intent unresolved and quarantines the lane.
//! - **Scoped transport.** Per call the bin builds a resource view and (for an OAuth server) an
//!   OAuth view, both a `PolicedPort` from `outbound_io::for_class` (class `mcp`) over scoped
//!   `TimedHttp`, over the server's one long-lived `McpClientImpl` (era and token state are
//!   shared, the I/O is per call).
//! - **Reads.** [`LiveButlerMcpPort::paired_read`] submits the Calendar and Slack jobs, then
//!   waits for both results or the firing's death, then cancels the call scopes.
//! - **Write.** [`door_pick`] is the Director chain D1..D6 and the waiter's terminal protocol;
//!   the job body (P0 then `McpClientAdapter::call_write`) runs on the lane worker.
//!
//! A [`FiringScope`] is an execution bound, never an authorization.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use maos_domain::invariants::i1::CapabilityToken;
use maos_domain::outbound::{ResolveFailed, ResolveHost};
use maos_domain::outbound_declaration::OutboundClass;
use maos_domain::ports::mcp::{
    AuditState, CallId, CallScope, Channel, ClaimStage, ClaimToken, IntentState, McpClientPort,
    McpError, NotDispatchedReason, Outcome, TerminalKind, UnknownDetail,
};
use maos_kernel_core::api::{FiringScope, McpClientAdapter, ScopeRefusal};
use maos_kernel_core::capability::CapabilityRegistryAdapter;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::mcp::{ExtractError, OperationClass, WriteContext, WriteFault};
use maos_kernel_core::scheduler::control_block::{
    make_spirit_obj_with_scoped_idle, AnySpiritObj, ScopedIdleHooks, SpiritControlBlock,
};
use maos_kernel_core::scheduler::HookDispatcher;
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_mcp::{McpClient, McpClientImpl, ScopedIo};
use maos_secrets::timed_http::Timeouts;

use crate::bounded_resolver::{BoundedResolver, RESOLVE_DEADLINE};
use crate::mcp_oauth::ServerPolicy;
use crate::outbound_io::{for_class, Inner};

/// How long after the cancel the waiter lets the worker ack before it applies the knowledge
/// table of the terminal protocol.
pub const WRITE_ACK_GRACE: Duration = Duration::from_millis(1500);
/// How long a `Pending` intent is given to resolve before the waiter replies
/// `pick_outcome_finalizing`.
pub const INTENT_GRACE: Duration = Duration::from_millis(1000);
/// How long a `Held` or `Appending` claim is given before the waiter takes over or stops
/// waiting.
pub const FINALIZE_GRACE: Duration = Duration::from_millis(1000);
/// How long the waiter waits for its helper's outcome or closing row before it reports.
pub const APPEND_REPORT_BOUND: Duration = Duration::from_millis(2000);
/// The waiter's poll interval: how soon it notices a dead firing.
pub const WAIT_POLL: Duration = Duration::from_millis(25);
/// Bound of [`LaneTable::shutdown`]'s join of the workers.
pub const SHUTDOWN_JOIN: Duration = Duration::from_millis(1500);
/// Response cap of the resource view (the 64 KiB default stays on the OAuth view).
pub const RESOURCE_MAX_RESPONSE: usize = 10 * 1024 * 1024;
/// Response cap of the OAuth view.
pub const AUTH_MAX_RESPONSE: usize = 64 * 1024;

/// The five bounds above, so a test shortens them without touching the constants.
#[derive(Debug, Clone, Copy)]
pub struct Graces {
    pub ack: Duration,
    pub intent: Duration,
    pub finalize: Duration,
    pub append_report: Duration,
    pub poll: Duration,
}

impl Default for Graces {
    fn default() -> Self {
        Self {
            ack: WRITE_ACK_GRACE,
            intent: INTENT_GRACE,
            finalize: FINALIZE_GRACE,
            append_report: APPEND_REPORT_BOUND,
            poll: WAIT_POLL,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The firing handle
// ---------------------------------------------------------------------------------------------

/// Butler's [`butler::FiringHandle`] over a kernel [`FiringScope`]: `is_current` is
/// `FiringScope::is_live()` (atomics only, lock-free).
#[derive(Clone)]
pub struct ScopeFiring(pub Arc<FiringScope>);

impl ScopeFiring {
    #[must_use]
    pub fn new(scope: Arc<FiringScope>) -> Self {
        Self(scope)
    }
}

impl butler::FiringHandle for ScopeFiring {
    fn pid(&self) -> u32 {
        self.0.pid()
    }
    fn deadline(&self) -> Instant {
        self.0.deadline()
    }
    fn is_current(&self) -> bool {
        self.0.is_live()
    }
}

/// Every Butler builder's object: the Butler with its scoped-idle capability, so the
/// dispatcher binds the object, generation and epoch before queueing and the door reads the
/// runtime-owned handle (`Butler::runtime_handle`) from the kernel.
#[must_use]
pub fn butler_spirit_obj(butler: butler::Butler) -> Arc<dyn AnySpiritObj> {
    make_spirit_obj_with_scoped_idle(
        butler,
        ScopedIdleHooks {
            idle: |butler, ctx, scope| {
                butler.on_idle_scoped(ctx, &ScopeFiring::new(Arc::clone(scope)));
            },
            handle: butler::Butler::runtime_handle,
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Scoped DNS
// ---------------------------------------------------------------------------------------------

/// The per-call resolver view (H2): resolves with `min(RESOLVE_DEADLINE, scope remaining)` and
/// re-checks the scope after the answer, so a late answer is refused before bind and dial.
#[derive(Clone)]
pub struct ScopedResolver {
    inner: BoundedResolver,
    scope: CallScope,
}

impl ScopedResolver {
    #[must_use]
    pub fn new(inner: BoundedResolver, scope: CallScope) -> Self {
        Self { inner, scope }
    }

    fn dead(&self) -> bool {
        self.scope.is_cancelled() || self.scope.wall_passed()
    }
}

impl ResolveHost for ScopedResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
        if self.dead() {
            return Err(ResolveFailed);
        }
        let remaining = self
            .scope
            .deadline()
            .saturating_duration_since(Instant::now());
        let bound = remaining.min(RESOLVE_DEADLINE);
        if bound.is_zero() {
            return Err(ResolveFailed);
        }
        let answer = self.inner.with_deadline(bound).resolve(host, port)?;
        // A late answer is refused before anything binds or dials.
        if self.dead() {
            return Err(ResolveFailed);
        }
        Ok(answer)
    }
}

// ---------------------------------------------------------------------------------------------
// Lanes
// ---------------------------------------------------------------------------------------------

/// The state of one lane. `Settling` and `Quarantined` refuse writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneState {
    Open,
    Settling,
    Quarantined,
}

/// The lane's whole mutable state, one mutex: the state, the lease and the settlement holds
/// (a waiter's reservation of a terminal claim or its helper's pending append). Every
/// transition is one locked check-and-set, so no predicate is read stale.
struct LaneCore {
    state: LaneState,
    leased: bool,
    holds: u32,
}

impl LaneCore {
    /// `Settling → Open` once the lease is acked and no settlement hold is outstanding.
    fn try_reopen(&mut self) {
        if self.state == LaneState::Settling && !self.leased && self.holds == 0 {
            self.state = LaneState::Open;
        }
    }

    /// `Open → Settling`; a quarantined lane stays quarantined.
    fn settling(&mut self) {
        if self.state == LaneState::Open {
            self.state = LaneState::Settling;
        }
    }
}

/// Why a lease was refused; nothing was consumed and nothing was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneRefused {
    /// A job is running (one running, zero queued).
    Busy,
    /// A write's outcome or closing row is not yet resolved.
    Settling,
    /// An audit append failed, a worker panicked or the lane is closed.
    Quarantined,
}

impl LaneRefused {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Busy => "lane_busy",
            Self::Settling => "lane_settling",
            Self::Quarantined => "lane_quarantined",
        }
    }
}

struct LaneInner {
    server: &'static str,
    core: Mutex<LaneCore>,
    worker: OnceLock<ThreadId>,
    /// The scope of the job holding the lease (so a shutdown can cancel it).
    active: Mutex<Option<CallScope>>,
}

impl LaneInner {
    fn core(&self) -> std::sync::MutexGuard<'_, LaneCore> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn state(&self) -> LaneState {
        self.core().state
    }

    fn quarantine(&self) {
        self.core().state = LaneState::Quarantined;
    }

    /// The waiter is about to claim (or take over) a terminal claim: the lane is `Settling`
    /// and held **before** the claim is visible, so the worker's lease release cannot reopen
    /// it. Pair with [`Self::release`] (claim lost) or the helper's recorded append.
    fn reserve(&self) {
        let mut core = self.core();
        core.holds += 1;
        core.settling();
    }

    /// Drops one settlement hold; the lane reopens only if nothing else keeps it.
    fn release(&self) {
        let mut core = self.core();
        core.holds = core.holds.saturating_sub(1);
        core.try_reopen();
    }

    /// A pending intent or an append in flight with no helper: `Settling` until the worker
    /// resolves it (and the lease acks), or restart.
    fn settle_pending(&self) {
        let mut core = self.core();
        core.settling();
        core.try_reopen();
    }

    fn active(&self) -> std::sync::MutexGuard<'_, Option<CallScope>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A lane's exclusive right to run one job. Released when the worker acks (the job body
/// returned) or unwinds, never at the waiter's return.
#[must_use = "dropping the lease releases the lane"]
pub struct Lease {
    inner: Arc<LaneInner>,
    scope: Option<CallScope>,
    write: bool,
}

impl Lease {
    /// Binds the job's scope (shutdown cancels it; a write's panic finalizes it state-only).
    pub fn bind(&mut self, scope: CallScope, write: bool) {
        *self.inner.active() = Some(scope.clone());
        self.scope = Some(scope);
        self.write = write;
    }

    /// The sink an adapter reports an unrecorded audit row to: it quarantines this lane.
    #[must_use]
    pub fn fault_sink(&self) -> maos_kernel_core::mcp::FaultSink {
        let inner = Arc::clone(&self.inner);
        Arc::new(move |_fault: WriteFault| inner.quarantine())
    }
}

/// State-only finalization after a worker panic (no I/O, no audit append): an open claim is
/// staked and finalized (`Unknown(IntentOnly)` if the request may have been sent, else
/// `NotDispatched`), a held claim is taken over and finalized, a pending intent stays
/// unresolved (stderr `write-intent-unresolved`).
fn finalize_state_only(scope: &CallScope) {
    scope.cancel();
    let outcome_of = |kind: TerminalKind| match kind {
        TerminalKind::NotDispatched => Outcome::NotDispatched(NotDispatchedReason::Cancelled),
        TerminalKind::Returned => Outcome::Returned,
        TerminalKind::Unknown => Outcome::Unknown(AuditState::IntentOnly),
    };
    match scope.intent_state() {
        IntentState::Pending => {
            eprintln!("{}", WriteFault::IntentUnresolved.stderr_line());
        }
        IntentState::Committed => match scope.claim_stage() {
            ClaimStage::Open => {
                let kind = if scope.may_have_sent() {
                    TerminalKind::Unknown
                } else {
                    TerminalKind::NotDispatched
                };
                if let Ok(token) = scope.claim(kind) {
                    let _ = scope.finalize(&token, outcome_of(kind));
                }
            }
            ClaimStage::Held => {
                if let Ok(token) = scope.take_over() {
                    let _ = scope.finalize(&token, outcome_of(token.kind()));
                }
            }
            ClaimStage::Appending | ClaimStage::Final => {}
        },
        IntentState::NotStarted | IntentState::Failed => {}
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.write && thread::panicking() {
            if let Some(scope) = &self.scope {
                finalize_state_only(scope);
            }
            self.inner.quarantine();
        }
        *self.inner.active() = None;
        let mut core = self.inner.core();
        core.leased = false;
        core.try_reopen();
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// The answer of a submitted job.
pub struct Pending<T> {
    rx: Receiver<T>,
}

/// One wait on a [`Pending`].
pub enum Wait<T> {
    Got(T),
    TimedOut,
    /// The job died without answering (its worker unwound).
    Gone,
}

impl<T> Pending<T> {
    #[must_use]
    pub fn wait(&self, bound: Duration) -> Wait<T> {
        match self.rx.recv_timeout(bound) {
            Ok(value) => Wait::Got(value),
            Err(RecvTimeoutError::Timeout) => Wait::TimedOut,
            Err(RecvTimeoutError::Disconnected) => Wait::Gone,
        }
    }
}

/// One server's lane: a dedicated worker thread and its state.
pub struct Lane {
    inner: Arc<LaneInner>,
    tx: Mutex<Option<SyncSender<Job>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Lane {
    /// Starts the worker. A worker that cannot start leaves the lane `Quarantined`.
    #[must_use]
    pub fn new(server: &'static str) -> Self {
        let inner = Arc::new(LaneInner {
            server,
            core: Mutex::new(LaneCore {
                state: LaneState::Open,
                leased: false,
                holds: 0,
            }),
            worker: OnceLock::new(),
            active: Mutex::new(None),
        });
        let (tx, rx) = mpsc::sync_channel::<Job>(1);
        let worker = Arc::clone(&inner);
        let started = thread::Builder::new()
            .name(format!("maos-lane-{server}"))
            .spawn(move || {
                let _ = worker.worker.set(thread::current().id());
                while let Ok(job) = rx.recv() {
                    // A panicking job unwinds its lease (the lane guard) and the worker lives on.
                    let _ = std::panic::catch_unwind(AssertUnwindSafe(job));
                }
            });
        let (tx, handle) = match started {
            Ok(handle) => (Some(tx), Some(handle)),
            Err(_) => {
                inner.quarantine();
                (None, None)
            }
        };
        Self {
            inner,
            tx: Mutex::new(tx),
            thread: Mutex::new(handle),
        }
    }

    #[must_use]
    pub fn server(&self) -> &'static str {
        self.inner.server
    }

    #[must_use]
    pub fn state(&self) -> LaneState {
        self.inner.state()
    }

    /// Whether a lease is out (the worker has not acked).
    #[must_use]
    pub fn is_leased(&self) -> bool {
        self.inner.core().leased
    }

    /// The worker thread's id (`None` until it started): bin tests assert a job ran there.
    #[must_use]
    pub fn worker_thread_id(&self) -> Option<ThreadId> {
        self.inner.worker.get().copied()
    }

    /// Takes the lane's one lease: `Open` and idle, else a typed refusal.
    ///
    /// # Errors
    /// [`LaneRefused`].
    pub fn lease(&self) -> Result<Lease, LaneRefused> {
        let mut core = self.inner.core();
        match (core.state, core.leased) {
            (LaneState::Quarantined, _) => return Err(LaneRefused::Quarantined),
            (LaneState::Settling, _) => return Err(LaneRefused::Settling),
            (LaneState::Open, true) => return Err(LaneRefused::Busy),
            (LaneState::Open, false) => core.leased = true,
        }
        drop(core);
        Ok(Lease {
            inner: Arc::clone(&self.inner),
            scope: None,
            write: false,
        })
    }

    /// Runs `body` on the lane's worker thread and delivers its value. The lease is released
    /// when the body returns or unwinds (before the value is sent).
    ///
    /// # Errors
    /// [`LaneRefused::Quarantined`] when the lane is closed (the lease is released).
    pub fn submit<T: Send + 'static>(
        &self,
        lease: Lease,
        body: impl FnOnce() -> T + Send + 'static,
    ) -> Result<Pending<T>, LaneRefused> {
        let (result_tx, result_rx) = mpsc::sync_channel::<T>(1);
        let job: Job = Box::new(move || {
            let value = body();
            drop(lease);
            let _ = result_tx.send(value);
        });
        let guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        let Some(tx) = guard.as_ref() else {
            return Err(LaneRefused::Quarantined);
        };
        match tx.try_send(job) {
            Ok(()) => Ok(Pending { rx: result_rx }),
            Err(TrySendError::Full(_)) => Err(LaneRefused::Busy),
            Err(TrySendError::Disconnected(_)) => Err(LaneRefused::Quarantined),
        }
    }

    /// Closes the lane: no new lease, the running job's scope is cancelled, the worker is
    /// joined for at most `bound`. Returns whether the worker ended.
    pub fn shutdown(&self, bound: Duration) -> bool {
        self.inner.quarantine();
        let active = self.inner.active().clone();
        if let Some(scope) = active {
            scope.cancel();
        }
        drop(self.tx.lock().unwrap_or_else(|e| e.into_inner()).take());
        let Some(handle) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return true;
        };
        let end = Instant::now() + bound;
        while !handle.is_finished() {
            if Instant::now() >= end {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
        handle.join().is_ok()
    }
}

/// The process-wide lanes, one per Butler server.
pub struct LaneTable {
    calendar: Lane,
    slack: Lane,
    linear: Lane,
    figma: Lane,
    graces: Graces,
}

impl LaneTable {
    #[must_use]
    pub fn new() -> Self {
        Self::with_graces(Graces::default())
    }

    #[must_use]
    pub fn with_graces(graces: Graces) -> Self {
        Self {
            calendar: Lane::new("calendar"),
            slack: Lane::new("slack"),
            linear: Lane::new("linear"),
            figma: Lane::new("figma"),
            graces,
        }
    }

    /// The lane of `server`: every server has its own.
    #[must_use]
    pub fn lane(&self, server: &str) -> Option<&Lane> {
        match server {
            "calendar" => Some(&self.calendar),
            "slack" => Some(&self.slack),
            "linear" => Some(&self.linear),
            "figma" => Some(&self.figma),
            _ => None,
        }
    }

    #[must_use]
    pub fn graces(&self) -> Graces {
        self.graces
    }

    /// Cancels every running job and joins the workers for at most `bound` in total.
    pub fn shutdown(&self, bound: Duration) -> bool {
        let end = Instant::now() + bound;
        [&self.calendar, &self.slack, &self.linear, &self.figma]
            .into_iter()
            .fold(true, |joined, lane| {
                let left = end.saturating_duration_since(Instant::now());
                lane.shutdown(left) && joined
            })
    }
}

impl Default for LaneTable {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------
// Injection seams for bin tests
// ---------------------------------------------------------------------------------------------

/// The result of a read job body.
pub type ReadResult = Result<serde_json::Value, butler::ButlerMcpError>;
/// A read job body (runs on the lane worker).
pub type ReadBody = Box<dyn FnOnce() -> ReadResult + Send>;
/// The result of the Linear write job body.
pub type WriteResult = Result<butler::LinearNoteWritten, McpError>;
/// The Linear write job body (runs on the lane worker; its first production step is P0).
pub type WriteBody = Box<dyn FnOnce() -> WriteResult + Send>;

/// The seams bin tests use to place barriers and script I/O; production is [`ProductionHooks`].
pub trait LaneHooks: Send + Sync {
    /// Runs on the worker before the production body's liveness check (N6b parks here).
    fn before_liveness(&self, _server: &str) {}

    /// Replaces the per-call I/O views of a server's scoped client (a scripted I/O port).
    /// `None` builds the production views (`ServerEndpoint::production_io`).
    fn scoped_io(&self, _server: &str, _scope: &CallScope) -> Option<ScopedIo> {
        None
    }

    /// Wraps the scoped client the adapter calls (an injected client wrapper, N6d).
    fn wrap_client(
        &self,
        _server: &str,
        client: Arc<dyn McpClient + Send + Sync>,
    ) -> Arc<dyn McpClient + Send + Sync> {
        client
    }

    /// Replaces or wraps a read job body (lane job-body injection).
    fn read_body(&self, _server: &str, _scope: &CallScope, production: ReadBody) -> ReadBody {
        production
    }

    /// Replaces or wraps the Linear write job body (lane job-body injection; the scope is the
    /// call's, so a body may drive its states directly).
    fn write_body(&self, _scope: &CallScope, production: WriteBody) -> WriteBody {
        production
    }

    /// The waiter owns a terminal claim and has not yet begun its helper (a barrier: the
    /// worker may ack and release its lease here).
    fn waiter_claimed(&self) {}
}

/// No injection.
pub struct ProductionHooks;

impl LaneHooks for ProductionHooks {}

// ---------------------------------------------------------------------------------------------
// The scoped client of one server
// ---------------------------------------------------------------------------------------------

/// Per-exchange timeouts of the resource view (the wall clamps every phase further).
const RESOURCE_TIMEOUTS: Timeouts = Timeouts {
    connect: Duration::from_secs(2),
    io: Duration::from_secs(10),
    overall: Duration::from_secs(30),
    probe: Duration::from_secs(2),
};

/// One Butler server: its long-lived client (era and token state), its outbound policies and
/// its own resolver (a hung lookup for one server's hosts fails no other server).
pub struct ServerEndpoint {
    name: &'static str,
    client: McpClientImpl,
    policy: ServerPolicy,
    resolver: BoundedResolver,
}

impl ServerEndpoint {
    #[must_use]
    pub fn new(
        name: &'static str,
        client: McpClientImpl,
        policy: ServerPolicy,
        resolver: BoundedResolver,
    ) -> Self {
        Self {
            name,
            client,
            policy,
            resolver,
        }
    }

    /// The production per-call I/O (H2): the resource view with the server's policy and, for
    /// an OAuth server, the OAuth view with the per-server OAuth policy; both resolve through
    /// the call's [`ScopedResolver`].
    ///
    ///
    /// Both views come from the one factory in class `mcp` (D-35.2-01 A): the server's flags are
    /// the base policy and the operator's declarations add their exact endpoints.
    #[must_use]
    pub fn production_io(&self, scope: &CallScope) -> ScopedIo {
        let resolver = ScopedResolver::new(self.resolver.clone(), scope.clone());
        let declarations = &self.policy.declarations;
        let resource = for_class(
            OutboundClass::Mcp,
            declarations,
            resolver.clone(),
            self.policy.resource,
            Inner::TimedHttpScoped {
                timeouts: RESOURCE_TIMEOUTS,
                scope: scope.clone(),
                max_response: RESOURCE_MAX_RESPONSE,
                channel: Channel::Resource,
            },
        );
        let oauth = self.policy.oauth.map(|policy| {
            for_class(
                OutboundClass::Mcp,
                declarations,
                resolver,
                policy,
                Inner::TimedHttpScoped {
                    timeouts: Timeouts::default(),
                    scope: scope.clone(),
                    max_response: AUTH_MAX_RESPONSE,
                    channel: Channel::Auth,
                },
            )
        });
        ScopedIo {
            scope: scope.clone(),
            resource,
            oauth,
        }
    }

    /// The scoped client of one call.
    ///
    /// # Errors
    /// `NotDispatched(NoScopedTransport)` when no scoped I/O can be built.
    pub fn scoped_client(
        &self,
        scope: &CallScope,
        hooks: &dyn LaneHooks,
    ) -> Result<Arc<dyn McpClient + Send + Sync>, McpError> {
        let io = hooks
            .scoped_io(self.name, scope)
            .unwrap_or_else(|| self.production_io(scope));
        let client: Arc<dyn McpClient + Send + Sync> = Arc::new(self.client.scoped(io));
        Ok(hooks.wrap_client(self.name, client))
    }
}

// ---------------------------------------------------------------------------------------------
// The port
// ---------------------------------------------------------------------------------------------

enum Event {
    Done(usize, ReadResult),
    /// The worker asks the waiter (which holds the borrowed firing) whether it is still live.
    Live(SyncSender<bool>),
}

/// What the waiter may need after P0 to append a closing row: the write's adapter and context.
struct WriteJob {
    adapter: Arc<McpClientAdapter>,
    ctx: WriteContext,
}

type WriteCell = Arc<Mutex<Option<Arc<WriteJob>>>>;

struct PortCore {
    lanes: Arc<LaneTable>,
    servers: BTreeMap<&'static str, ServerEndpoint>,
    capability: Arc<CapabilityRegistryAdapter>,
    enterprise_runtime: Option<Arc<crate::enterprise_identity::EnterpriseRuntime>>,
    enterprise_pdp_runtime: Option<crate::enterprise_pdp_runtime::EnterprisePdpRuntime>,
    /// Where a refused mint's receipt goes, and the log the adapters append to.
    journal: Arc<TransparencyLogAdapter>,
    telemetry: Arc<IacRtMetrics>,
    spirit_id: String,
    hooks: Arc<dyn LaneHooks>,
}

/// The live Butler MCP port: the reads of a pass (`butler::ButlerMcpPort`) and the Director's
/// Linear write ([`door_pick`]). Holds no pid: every mint runs at the firing's admitted pid.
#[derive(Clone)]
pub struct LiveButlerMcpPort {
    core: Arc<PortCore>,
}

/// The read specs of one pass.
struct ReadSpec {
    server: &'static str,
    tool: &'static str,
    args: serde_json::Value,
}

fn call_failed(server: &str, tool: &str, cause: McpError) -> butler::ButlerMcpError {
    butler::ButlerMcpError::CallFailed {
        server: server.into(),
        tool: tool.into(),
        cause,
    }
}

fn refused_reason(refused: LaneRefused) -> McpError {
    let _ = refused;
    McpError::NotDispatched(NotDispatchedReason::LaneRefused)
}

fn dead_reason(scope: &CallScope) -> NotDispatchedReason {
    if scope.wall_passed() {
        NotDispatchedReason::WallPassed
    } else {
        NotDispatchedReason::Cancelled
    }
}

impl PortCore {
    fn mint(
        &self,
        pid: u32,
        server: &str,
        tool: &str,
    ) -> Result<CapabilityToken, crate::worker_spawn::GovernedMintError> {
        crate::worker_spawn::issue_governed_mcp_capability(
            self.capability.as_ref(),
            self.enterprise_runtime.as_deref(),
            self.enterprise_pdp_runtime.as_ref(),
            &self.journal,
            pid,
            &self.spirit_id,
            server,
            tool,
            // The kernel's `McpClientAdapter` verifies against `[0u8; 32]`.
            [0u8; 32],
        )
    }

    fn adapter(
        &self,
        client: Arc<dyn McpClient + Send + Sync>,
        class: OperationClass,
    ) -> McpClientAdapter {
        McpClientAdapter::with_class(
            client,
            Arc::clone(&self.capability),
            Arc::clone(&self.journal),
            Arc::clone(&self.telemetry),
            class,
        )
    }

    /// The production body of one read (the worker): liveness first, then the mint at the
    /// firing's pid, then the scoped governed call.
    fn run_read(
        &self,
        spec: &ReadSpec,
        scope: &CallScope,
        pid: u32,
        ask_live: &dyn Fn() -> bool,
    ) -> ReadResult {
        use butler::ButlerMcpError as E;
        let (server, tool) = (spec.server, spec.tool);
        self.hooks.before_liveness(server);
        // P0 (reads): the liveness check precedes the capability mint.
        if !ask_live() || scope.is_cancelled() {
            return Err(call_failed(
                server,
                tool,
                McpError::NotDispatched(dead_reason(scope)),
            ));
        }
        let token = self.mint(pid, server, tool).map_err(|e| match e {
            crate::worker_spawn::GovernedMintError::ContextExhausted => E::ContextExhausted,
            _ => E::TokenIssuanceFailed,
        })?;
        let endpoint = self
            .servers
            .get(server)
            .ok_or_else(|| call_failed(server, tool, McpError::Unconfigured))?;
        let client = endpoint
            .scoped_client(scope, self.hooks.as_ref())
            .map_err(|e| call_failed(server, tool, e))?;
        let adapter = self.adapter(client, OperationClass::Read);
        let response = adapter
            .call(&token, server, tool, spec.args.clone())
            .map_err(|e| match e {
                McpError::CapabilityDenied { .. } => E::Unauthorized,
                McpError::ContextExhausted { .. } => E::ContextExhausted,
                // The kernel adapter flattens the live client's `Unconfigured` to its text.
                McpError::Transport(text) if text == McpError::Unconfigured.to_string() => {
                    call_failed(server, tool, McpError::Unconfigured)
                }
                other => call_failed(server, tool, other),
            })?;
        maos_mcp::drivers::butler::extract_content(&response)
            .map_err(|cause| call_failed(server, tool, cause))
    }
}

impl LiveButlerMcpPort {
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        lanes: Arc<LaneTable>,
        servers: Vec<ServerEndpoint>,
        capability: Arc<CapabilityRegistryAdapter>,
        enterprise_runtime: Option<Arc<crate::enterprise_identity::EnterpriseRuntime>>,
        enterprise_pdp_runtime: Option<crate::enterprise_pdp_runtime::EnterprisePdpRuntime>,
        journal: Arc<TransparencyLogAdapter>,
        telemetry: Arc<IacRtMetrics>,
        spirit_id: &str,
    ) -> Self {
        Self {
            core: Arc::new(PortCore {
                lanes,
                servers: servers
                    .into_iter()
                    .map(|endpoint| (endpoint.name, endpoint))
                    .collect(),
                capability,
                enterprise_runtime,
                enterprise_pdp_runtime,
                journal,
                telemetry,
                spirit_id: spirit_id.to_owned(),
                hooks: Arc::new(ProductionHooks),
            }),
        }
    }

    /// Installs the test seams. Call before the port is shared.
    #[must_use]
    pub fn with_hooks(mut self, hooks: Arc<dyn LaneHooks>) -> Self {
        if let Some(core) = Arc::get_mut(&mut self.core) {
            core.hooks = hooks;
        }
        self
    }

    #[must_use]
    pub fn lanes(&self) -> &Arc<LaneTable> {
        &self.core.lanes
    }

    /// Whether `server` is configured on this port.
    #[must_use]
    pub fn has_server(&self, server: &str) -> bool {
        self.core.servers.contains_key(server)
    }

    /// Cancels the running jobs and joins the lane workers for at most `bound`.
    pub fn shutdown(&self, bound: Duration) -> bool {
        self.core.lanes.shutdown(bound)
    }

    /// Submits one read to its lane; the result arrives as an [`Event::Done`].
    fn submit_read(
        &self,
        index: usize,
        spec: ReadSpec,
        scope: CallScope,
        pid: u32,
        events: Sender<Event>,
    ) -> Result<(), butler::ButlerMcpError> {
        let (server, tool) = (spec.server, spec.tool);
        let lane = self
            .core
            .lanes
            .lane(server)
            .ok_or_else(|| call_failed(server, tool, McpError::UnknownServer(server.into())))?;
        let mut lease = lane
            .lease()
            .map_err(|refused| call_failed(server, tool, refused_reason(refused)))?;
        lease.bind(scope.clone(), false);
        let core = Arc::clone(&self.core);
        let body_scope = scope.clone();
        let done = events.clone();
        let production: ReadBody = Box::new(move || {
            let ask = {
                let events = events.clone();
                move || {
                    let (reply, answer) = mpsc::sync_channel::<bool>(1);
                    events.send(Event::Live(reply)).is_ok() && answer.recv().unwrap_or(false)
                }
            };
            core.run_read(&spec, &body_scope, pid, &ask)
        });
        let body = self.core.hooks.read_body(server, &scope, production);
        lane.submit(lease, move || {
            let result = body();
            let _ = done.send(Event::Done(index, result));
        })
        .map(|_| ())
        .map_err(|refused| call_failed(server, tool, refused_reason(refused)))
    }

    /// Submits every read, then waits for all results or the firing's death (it services the
    /// workers' liveness questions meanwhile), then cancels every call scope.
    fn drive_reads(
        &self,
        firing: &dyn butler::FiringHandle,
        specs: Vec<ReadSpec>,
    ) -> Vec<ReadResult> {
        let graces = self.core.lanes.graces();
        let (events_tx, events_rx) = mpsc::channel::<Event>();
        let labels: Vec<(&'static str, &'static str)> =
            specs.iter().map(|spec| (spec.server, spec.tool)).collect();
        let mut results: Vec<Option<ReadResult>> = specs.iter().map(|_| None).collect();
        let mut scopes = Vec::with_capacity(specs.len());
        let mut outstanding = 0usize;
        for (index, spec) in specs.into_iter().enumerate() {
            let scope = CallScope::new(firing.deadline(), false, CallId::generate());
            scopes.push(scope.clone());
            match self.submit_read(index, spec, scope, firing.pid(), events_tx.clone()) {
                Ok(()) => outstanding += 1,
                Err(error) => results[index] = Some(Err(error)),
            }
        }
        drop(events_tx);
        while outstanding > 0 {
            let remaining = firing.deadline().saturating_duration_since(Instant::now());
            match events_rx.recv_timeout(remaining.min(graces.poll)) {
                Ok(Event::Done(index, result)) => {
                    results[index] = Some(result);
                    outstanding -= 1;
                }
                Ok(Event::Live(reply)) => {
                    let _ = reply.send(firing.is_current());
                }
                Err(RecvTimeoutError::Timeout) => {
                    if !firing.is_current() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        // The call scopes end with the pass: a socket still open closes now.
        for scope in &scopes {
            scope.cancel();
        }
        results
            .into_iter()
            .zip(labels)
            .zip(scopes)
            .map(|((result, (server, tool)), scope)| {
                result.unwrap_or_else(|| {
                    Err(call_failed(
                        server,
                        tool,
                        McpError::NotDispatched(dead_reason(&scope)),
                    ))
                })
            })
            .collect()
    }
}

#[async_trait::async_trait]
impl butler::ButlerMcpPort for LiveButlerMcpPort {
    fn paired_read(&self, firing: &dyn butler::FiringHandle) -> butler::PairedRead {
        let mut results = self
            .drive_reads(
                firing,
                vec![
                    ReadSpec {
                        server: "calendar",
                        tool: "list_events",
                        args: maos_mcp::drivers::butler::calendar_list_events_args(),
                    },
                    ReadSpec {
                        server: "slack",
                        tool: "list_messages",
                        args: maos_mcp::drivers::butler::slack_list_messages_args(),
                    },
                ],
            )
            .into_iter();
        let decode = |result: Option<ReadResult>, server: &str, tool: &str| {
            result.unwrap_or_else(|| Err(call_failed(server, tool, McpError::Unconfigured)))
        };
        let calendar = decode(results.next(), "calendar", "list_events").and_then(|content| {
            serde_json::from_value(content).map_err(|e| {
                call_failed("calendar", "list_events", McpError::Decode(e.to_string()))
            })
        });
        let comms = decode(results.next(), "slack", "list_messages").and_then(|content| {
            serde_json::from_value(content)
                .map_err(|e| call_failed("slack", "list_messages", McpError::Decode(e.to_string())))
        });
        butler::PairedRead { calendar, comms }
    }

    async fn fetch_figma_summary(
        &self,
        firing: &dyn butler::FiringHandle,
    ) -> Result<serde_json::Value, butler::ButlerMcpError> {
        self.drive_reads(
            firing,
            vec![ReadSpec {
                server: "figma",
                tool: "get_file",
                args: maos_mcp::drivers::butler::figma_get_file_args(),
            }],
        )
        .pop()
        .unwrap_or_else(|| Err(call_failed("figma", "get_file", McpError::Unconfigured)))
    }
}

// ---------------------------------------------------------------------------------------------
// The Director write chain (D1..D6) and the waiter's terminal protocol
// ---------------------------------------------------------------------------------------------

/// A pick refused before anything was consumed (nothing sent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickRefusal {
    pub code: &'static str,
    pub detail: String,
    /// `true`: the request conflicts with the current state (409); `false`: the handler failed.
    pub conflict: bool,
}

/// What the door replies to a pick.
pub enum PickReply {
    /// The pick completed (written, reminder, snooze, unconfigured or any other typed effect).
    Completed(butler::OptionPickOutcome),
    /// The decision is recorded and consumed and the write provably sent nothing
    /// (`pick_not_dispatched`), may have been sent (`pick_outcome_unknown`) or was answered
    /// with a definitive error (`pick_write_failed`); typed in `outcome.effect`.
    Consumed {
        code: &'static str,
        outcome: butler::OptionPickOutcome,
    },
    /// The decision is recorded and consumed; a pending intent or outcome append has not
    /// resolved (`pick_outcome_finalizing`). Never `NotDispatched`.
    Finalizing { action: butler::OptionAction },
    /// Nothing was consumed.
    Refused(PickRefusal),
}

fn refuse(code: &'static str, detail: impl Into<String>, conflict: bool) -> PickReply {
    PickReply::Refused(PickRefusal {
        code,
        detail: detail.into(),
        conflict,
    })
}

fn refuse_scope(refusal: ScopeRefusal) -> PickReply {
    refuse(
        "pick_scope_refused",
        format!("the pick's scope was refused ({refusal:?}); nothing was recorded"),
        true,
    )
}

fn refuse_lane(refused: LaneRefused) -> PickReply {
    let code = match refused {
        LaneRefused::Busy => "pick_lane_busy",
        LaneRefused::Settling => "pick_lane_settling",
        LaneRefused::Quarantined => "pick_lane_quarantined",
    };
    refuse(
        code,
        format!(
            "the linear lane refused the pick ({}); nothing was recorded",
            refused.code()
        ),
        true,
    )
}

/// The stable door code of a Butler pick error (the existing codes kept).
fn refuse_butler(error: &butler::ButlerMcpError, pick: usize) -> PickReply {
    use butler::ButlerMcpError as E;
    match error {
        E::NoPendingNotification => refuse("no_pending_notification", error.to_string(), true),
        E::PickOutOfRange { .. } => refuse("pick_out_of_range", error.to_string(), true),
        E::UndeclaredAction(_) => refuse("undeclared_action", error.to_string(), true),
        E::NotificationChanged => refuse("pick_notification_changed", error.to_string(), true),
        E::FiringNotCurrent => refuse("pick_scope_refused", error.to_string(), true),
        E::Ledger(_) => refuse("acceptance_ledger_failed", error.to_string(), false),
        _ => refuse(
            "mcp_failed",
            format!("pick {pick} was recorded; {error}"),
            false,
        ),
    }
}

/// The pick's answer classified for the door.
fn classify(outcome: butler::OptionPickOutcome) -> PickReply {
    let code = match &outcome.effect {
        butler::PickEffect::NotDispatched(_) => Some("pick_not_dispatched"),
        butler::PickEffect::RemoteOutcomeUnknown(_) => Some("pick_outcome_unknown"),
        // A definitive error answer after a sent write: consumed, never a completion.
        butler::PickEffect::Failed(_) => Some("pick_write_failed"),
        _ => None,
    };
    match code {
        Some(code) => PickReply::Consumed { code, outcome },
        None => PickReply::Completed(outcome),
    }
}

enum Settled {
    Reply(WriteResult),
    Finalizing,
}

/// A helper's finished append.
enum HelperDone {
    Closing,
    Unknown(UnknownDetail),
}

/// The waiter after the cancel: what it may conclude about the write, by the scope's state
/// (the table of "What the waiter may conclude at the wall").
fn settle(
    graces: Graces,
    hooks: &dyn LaneHooks,
    lane: &Arc<LaneInner>,
    scope: &CallScope,
    cell: &WriteCell,
    pending: &Pending<WriteResult>,
    mut gone: bool,
) -> Settled {
    if !gone {
        match pending.wait(graces.ack) {
            Wait::Got(result) => return Settled::Reply(result),
            Wait::Gone => gone = true,
            Wait::TimedOut => {}
        }
    }
    let wait_for = |bound: Duration, gone: &mut bool| -> Option<WriteResult> {
        if *gone {
            return None;
        }
        match pending.wait(bound) {
            Wait::Got(result) => Some(result),
            Wait::Gone => {
                *gone = true;
                None
            }
            Wait::TimedOut => None,
        }
    };
    for _ in 0..8 {
        match (scope.claim_stage(), scope.intent_state()) {
            (ClaimStage::Final, _) => return from_terminal(graces, scope, pending, gone),
            (ClaimStage::Open, IntentState::NotStarted | IntentState::Failed) => {
                // No intent row exists and `arm_write` can no longer succeed.
                if let Ok(token) = scope.claim(TerminalKind::NotDispatched) {
                    let reason = dead_reason(scope);
                    let _ = scope.finalize(&token, Outcome::NotDispatched(reason));
                    return Settled::Reply(Err(McpError::NotDispatched(reason)));
                }
            }
            (ClaimStage::Open, IntentState::Pending) => {
                if let Some(result) = wait_for(graces.intent, &mut gone) {
                    return Settled::Reply(result);
                }
                // Unknown whether the intent row committed: no claim, never `NotDispatched`.
                if scope.claim_stage() == ClaimStage::Open
                    && scope.intent_state() == IntentState::Pending
                {
                    lane.settle_pending();
                    return Settled::Finalizing;
                }
            }
            (ClaimStage::Open, IntentState::Committed) => {
                let kind = if scope.may_have_sent() {
                    TerminalKind::Unknown
                } else {
                    TerminalKind::NotDispatched
                };
                lane.reserve();
                match scope.claim(kind) {
                    Ok(token) => return helper_append(graces, hooks, lane, scope, cell, token),
                    Err(_) => lane.release(),
                }
            }
            (ClaimStage::Held, _) => {
                if let Some(result) = wait_for(graces.finalize, &mut gone) {
                    return Settled::Reply(result);
                }
                lane.reserve();
                match scope.take_over() {
                    Ok(token) => return helper_append(graces, hooks, lane, scope, cell, token),
                    Err(_) => lane.release(),
                }
            }
            (ClaimStage::Appending, _) => {
                if let Some(result) = wait_for(graces.finalize, &mut gone) {
                    return Settled::Reply(result);
                }
                if scope.claim_stage() == ClaimStage::Appending {
                    // The worker's append is slow; it is never revoked.
                    lane.settle_pending();
                    return Settled::Finalizing;
                }
            }
        }
    }
    lane.settle_pending();
    Settled::Finalizing
}

/// The reply of a scope whose terminal is final and whose worker did not (yet) answer.
fn from_terminal(
    graces: Graces,
    scope: &CallScope,
    pending: &Pending<WriteResult>,
    gone: bool,
) -> Settled {
    let unknown = |audit| Err(McpError::RemoteOutcomeUnknown(UnknownDetail { audit }));
    match scope.terminal() {
        Some(Outcome::NotDispatched(reason)) => {
            Settled::Reply(Err(McpError::NotDispatched(reason)))
        }
        Some(Outcome::Unknown(audit)) => Settled::Reply(unknown(audit)),
        Some(Outcome::Returned) => {
            // The value is the worker's: give it a bounded moment, else it is lost.
            if !gone {
                if let Wait::Got(result) = pending.wait(graces.append_report) {
                    return Settled::Reply(result);
                }
            }
            Settled::Reply(unknown(AuditState::IntentOnly))
        }
        None => Settled::Finalizing,
    }
}

/// The waiter's one helper thread: appends the closing row for a claim the waiter holds,
/// with the lane `Settling` **before** the report.
fn helper_append(
    graces: Graces,
    hooks: &dyn LaneHooks,
    lane: &Arc<LaneInner>,
    scope: &CallScope,
    cell: &WriteCell,
    token: ClaimToken,
) -> Settled {
    hooks.waiter_claimed();
    let kind = token.kind();
    let reason = dead_reason(scope);
    let unknown_reply =
        |audit| Settled::Reply(Err(McpError::RemoteOutcomeUnknown(UnknownDetail { audit })));
    let state_only = |token: &ClaimToken| {
        let outcome = match token.kind() {
            TerminalKind::NotDispatched => Outcome::NotDispatched(reason),
            TerminalKind::Returned => Outcome::Returned,
            TerminalKind::Unknown => Outcome::Unknown(AuditState::IntentOnly),
        };
        let _ = scope.finalize(token, outcome);
    };
    let job = cell.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (Some(job), true) = (job, kind != TerminalKind::Returned) else {
        // No adapter to append with (or a taken-over success claim whose row only the worker
        // could write): finalize state-only, the log reads unknown, the lane is quarantined.
        eprintln!("{}", WriteFault::OutcomeUnrecorded.stderr_line());
        lane.quarantine();
        lane.release();
        state_only(&token);
        return match kind {
            TerminalKind::NotDispatched => Settled::Reply(Err(McpError::NotDispatched(reason))),
            _ => unknown_reply(AuditState::IntentOnly),
        };
    };
    // The waiter's reservation (taken before the claim) is this helper's hold.
    let (done_tx, done_rx) = mpsc::channel::<Result<HelperDone, ()>>();
    let helper_scope = scope.clone();
    let helper_lane = Arc::clone(lane);
    let spawned = thread::Builder::new()
        .name(format!("maos-lane-append-{}", lane.server))
        .spawn(move || {
            let answer = match kind {
                TerminalKind::NotDispatched => job
                    .adapter
                    .record_not_dispatched(&helper_scope, &job.ctx, &token, reason)
                    .map(|audit| (audit, HelperDone::Closing)),
                _ => job
                    .adapter
                    .record_unknown(&helper_scope, &job.ctx, &token)
                    .map(|detail| (detail.audit, HelperDone::Unknown(detail))),
            };
            if let Ok((AuditState::Recorded, _)) = &answer {
                helper_lane.release();
            }
            let _ = done_tx.send(answer.map(|(_, done)| done).map_err(|_| ()));
        });
    if spawned.is_err() {
        lane.quarantine();
        lane.release();
        return match kind {
            TerminalKind::NotDispatched => Settled::Reply(Err(McpError::NotDispatched(reason))),
            _ => unknown_reply(AuditState::IntentOnly),
        };
    }
    match done_rx.recv_timeout(graces.append_report) {
        Ok(Ok(HelperDone::Closing)) => Settled::Reply(Err(McpError::NotDispatched(reason))),
        Ok(Ok(HelperDone::Unknown(detail))) => {
            Settled::Reply(Err(McpError::RemoteOutcomeUnknown(detail)))
        }
        // The claim was revoked: another resolver owns the terminal.
        Ok(Err(())) => match scope.terminal() {
            Some(Outcome::NotDispatched(reason)) => {
                Settled::Reply(Err(McpError::NotDispatched(reason)))
            }
            Some(Outcome::Unknown(audit)) => unknown_reply(audit),
            _ => Settled::Finalizing,
        },
        // No answer within the bound (or a dead helper): the reply is the conservative one and
        // the lane stays `Settling` until the append and the ack resolve it.
        Err(_) => match kind {
            TerminalKind::NotDispatched => Settled::Reply(Err(McpError::NotDispatched(reason))),
            _ => unknown_reply(AuditState::IntentOnly),
        },
    }
}

/// The waiter of one write (the door thread): polls until the firing dies or the worker
/// answers, cancels the call scope at the first death, then applies the terminal protocol.
fn await_write(
    graces: Graces,
    hooks: &dyn LaneHooks,
    lane: &Arc<LaneInner>,
    scope: &CallScope,
    firing: &FiringScope,
    cell: &WriteCell,
    pending: &Pending<WriteResult>,
) -> Settled {
    loop {
        let remaining = firing.deadline().saturating_duration_since(Instant::now());
        match pending.wait(remaining.min(graces.poll)) {
            Wait::Got(result) => return Settled::Reply(result),
            Wait::Gone => return settle(graces, hooks, lane, scope, cell, pending, true),
            Wait::TimedOut => {
                if !firing.is_live() {
                    break;
                }
            }
        }
    }
    scope.cancel();
    settle(graces, hooks, lane, scope, cell, pending, false)
}

impl LiveButlerMcpPort {
    /// P0 then `call_write` on the linear lane's worker. Returns the lane-owned pending
    /// answer; the caller (the door waiter) owns the terminal protocol.
    #[allow(clippy::too_many_arguments)]
    fn submit_linear_write(
        &self,
        lane: &Lane,
        mut lease: Lease,
        scope: &CallScope,
        firing: &Arc<FiringScope>,
        args: butler::LinearWriteArgs,
        cell: &WriteCell,
    ) -> Result<Pending<WriteResult>, LaneRefused> {
        lease.bind(scope.clone(), true);
        let sink = lease.fault_sink();
        let core = Arc::clone(&self.core);
        let (body_scope, body_firing, body_cell) = (
            scope.clone(),
            ScopeFiring::new(Arc::clone(firing)),
            Arc::clone(cell),
        );
        let production: WriteBody = Box::new(move || {
            use butler::FiringHandle as _;
            use NotDispatchedReason as Nd;
            core.hooks.before_liveness("linear");
            // P0: the liveness check first, then the mint at the firing's admitted pid.
            if !body_firing.is_current() {
                return Err(McpError::NotDispatched(dead_reason(&body_scope)));
            }
            let token = core
                .mint(body_firing.pid(), "linear", "create_issue")
                .map_err(|_| McpError::NotDispatched(Nd::CapabilityUnavailable))?;
            let endpoint = core
                .servers
                .get("linear")
                .ok_or(McpError::NotDispatched(Nd::NoScopedTransport))?;
            let client = endpoint
                .scoped_client(&body_scope, core.hooks.as_ref())
                .map_err(|_| McpError::NotDispatched(Nd::NoScopedTransport))?;
            let adapter = Arc::new(
                core.adapter(client, OperationClass::Write)
                    .with_fault_sink(sink),
            );
            let ctx = WriteContext {
                token,
                server: "linear".into(),
                tool: "create_issue".into(),
                args: maos_mcp::drivers::butler::linear_create_issue_args(
                    &args.title,
                    &args.content,
                ),
            };
            *body_cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(WriteJob {
                adapter: Arc::clone(&adapter),
                ctx: ctx.clone(),
            }));
            adapter.call_write(&body_scope, ctx, &|response| {
                butler::parse_linear_note_response(response).map_err(|_| ExtractError)
            })
        });
        let body = self.core.hooks.write_body(scope, production);
        lane.submit(lease, body)
    }
}

/// The Director's pick, D1..D6 (H3, O3, M8):
///
/// 1. **D1** the kernel's runtime-owned handle, generation and epoch (`live_scoped_identity`);
/// 2. **D2** the door's principal check;
/// 3. **D2b** `Butler::inspect_pick` (Reminder and Snooze skip D3..D6 and run their local
///    effect through `commit_pick`);
/// 4. **D3** `admit_operation_scope`;
/// 5. **D4** the canonical `call_id` and the `linear` lane lease (`Open` required);
/// 6. **D5** `Butler::commit_pick` (records, consumes, sends nothing);
/// 7. **D6** the job on the lane worker (P0, then `call_write`), the waiter, `finish_pick`.
///
/// With no port (no `--live` server) a Linear pick commits and finishes as unconfigured.
pub fn door_pick(
    port: Option<&LiveButlerMcpPort>,
    dispatcher: &HookDispatcher,
    scb: &Arc<SpiritControlBlock>,
    pick: usize,
    work_mode: &str,
) -> PickReply {
    // D1
    let live = match HookDispatcher::live_scoped_identity(scb) {
        Ok(live) => live,
        Err(refusal) => return refuse_scope(refusal),
    };
    let Some(butler) = butler::Butler::from_runtime_handle(&*live.handle) else {
        return refuse_scope(ScopeRefusal::NotScoped);
    };
    // D2
    if !butler.principal_bound() {
        return refuse(
            "principal_unbound",
            "no Butler principal bound at boot",
            true,
        );
    }
    // D2b
    let plan = match butler.inspect_pick(pick) {
        Ok(plan) => plan,
        Err(error) => return refuse_butler(&error, pick),
    };
    let linear_port = port.filter(|port| port.has_server("linear"));
    let Some(port) = linear_port.filter(|_| plan.action == butler::OptionAction::LinearNote) else {
        // Reminder, Snooze, or a Linear pick with nothing configured: a local effect.
        return match butler.handle_option_pick_planned(plan, work_mode, None) {
            Ok(outcome) => classify(outcome),
            Err(error) => refuse_butler(&error, pick),
        };
    };
    // D3
    let firing = match dispatcher.admit_operation_scope(scb, &live) {
        Ok(firing) => firing,
        Err(refusal) => return refuse_scope(refusal),
    };
    // D4
    let Ok(call_id) = CallId::parse(&ulid::Ulid::new().to_string()) else {
        return refuse(
            "pick_scope_refused",
            "no call id could be allocated; nothing was recorded",
            true,
        );
    };
    let Some(lane) = port.core.lanes.lane("linear") else {
        return refuse_lane(LaneRefused::Quarantined);
    };
    let lease = match lane.lease() {
        Ok(lease) => lease,
        Err(refused) => return refuse_lane(refused),
    };
    let lane_inner = Arc::clone(&lease.inner);
    // D5
    // D5 re-checks the admitted firing INSIDE the publication gate: a dead scope consumes
    // nothing, and returning drops the lease (the lane is released).
    let commit = match butler.commit_pick(plan, work_mode, &ScopeFiring::new(Arc::clone(&firing))) {
        Ok(commit) => commit,
        Err(error) => return refuse_butler(&error, pick),
    };
    let action = commit.action();
    let Some(args) = commit.linear_write() else {
        return match commit.finished() {
            Some(outcome) => classify(outcome.clone()),
            None => PickReply::Finalizing { action },
        };
    };
    // D6
    let scope = CallScope::new(firing.deadline(), true, call_id);
    let cell: WriteCell = Arc::default();
    let pending = match port.submit_linear_write(lane, lease, &scope, &firing, args, &cell) {
        Ok(pending) => pending,
        Err(refused) => {
            // The decision is consumed and nothing was sent: the lane closed under the pick.
            let _ = refused;
            return classify(butler::Butler::finish_pick(
                commit,
                Err(McpError::NotDispatched(NotDispatchedReason::LaneRefused)),
            ));
        }
    };
    let graces = port.core.lanes.graces();
    match await_write(
        graces,
        port.core.hooks.as_ref(),
        &lane_inner,
        &scope,
        &firing,
        &cell,
        &pending,
    ) {
        Settled::Reply(result) => classify(butler::Butler::finish_pick(commit, result)),
        Settled::Finalizing => PickReply::Finalizing { action },
    }
}

/// The door's pre-pick liveness (M2): `scb`'s published runtime declares the Butler class. The
/// last-attached seam Butler is never consulted (a staged or failed successor can be it);
/// `door_pick` D1 reads the published handle and refuses a stale or unloaded runtime typed.
pub fn is_butler_scb(scb: &SpiritControlBlock, is_butler_class: impl Fn(&str) -> bool) -> bool {
    scb.runtime_snapshot()
        .manifest
        .class
        .as_ref()
        .is_some_and(|class| is_butler_class(&class.name))
}

/// The operator-door outcome of a pick reply: a consumed decision that did not complete
/// (`pick_not_dispatched`, `pick_outcome_unknown`, `pick_write_failed`) is a 500, never a
/// `Completed` (H4).
#[must_use]
pub fn pick_outcome(
    reply: PickReply,
    spirit_id: &str,
    pick: usize,
) -> maos_control::OperatorOutcome {
    use maos_control::OperatorOutcome as O;
    let body = |outcome: &butler::OptionPickOutcome| {
        serde_json::json!({
            "spirit_id": spirit_id,
            "action": outcome.action.name(),
            "accepted": outcome.accepted,
            "effect": outcome.effect,
            "message": outcome.message,
        })
    };
    match reply {
        PickReply::Completed(outcome) => O::Completed(body(&outcome)),
        PickReply::Consumed { code, outcome } => O::Failed {
            code: code.into(),
            detail: body(&outcome).to_string(),
        },
        PickReply::Finalizing { action } => O::Failed {
            code: "pick_outcome_finalizing".into(),
            detail: format!(
                "pick {pick} ({}) was recorded and consumed; the write's outcome is not yet \
                 known (a pending intent or outcome append)",
                action.name()
            ),
        },
        PickReply::Refused(refusal) if refusal.conflict => O::Conflict {
            code: refusal.code.into(),
            detail: refusal.detail,
        },
        PickReply::Refused(refusal) => O::Failed {
            code: refusal.code.into(),
            detail: refusal.detail,
        },
    }
}
