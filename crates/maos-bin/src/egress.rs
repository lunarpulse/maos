//! Daemon custody and root ownership of per-Worker egress listeners.

use crate::budget_control::BudgetControl;
use crate::egress_budget::Binding;
use crate::egress_usage::{default_providers, ProviderKind, WorkerMeter};
use maos_domain::outbound::StreamPolicy;
use maos_domain::{host_grant::EgressDestination, invariants::i3::FrameOrigin};
use maos_egress::{
    Allowlist, BearerTable, Credential, ForeignConfig, ForeignProfile, Limits, ProxyConfig,
    ProxyGuard, Refusal, RefusalSink, UsageSink,
};
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

type Proxy = Arc<Mutex<ProxyGuard>>;

struct OwnerState {
    closed: bool,
    proxies: HashMap<u32, Proxy>,
    unconfirmed: HashSet<u32>,
    reported: HashSet<u32>,
    /// Leases kept because a container was not confirmed gone, by the name of that container.
    residue: HashMap<String, (u32, Proxy)>,
}
struct Shared {
    run_dir: PathBuf,
    table: Arc<BearerTable>,
    sink: Arc<JournalSink>,
    cancel: CancellationToken,
    state: Mutex<OwnerState>,
    /// The `worker_egress` allowance and the resolver vetting every upstream (Story 35.3).
    outbound: StreamPolicy,
    /// The endpoints whose inference replies are metered as provider spend.
    providers: Mutex<Vec<(EgressDestination, ProviderKind)>>,
    /// The budget controller a budgeted Worker's meter reserves in (Story 35.5), bound once at boot
    /// after the root is armed.
    budget: OnceLock<Arc<BudgetControl>>,
    /// The exclusive lifetime lease of this root: held for as long as the root lives, released by
    /// the kernel when the process dies. Another root recovers this root's unsettled attempts
    /// only by acquiring it.
    _lease: std::fs::File,
    /// This root's nonce, named by its lease and recorded on its pending rows.
    root: u32,
}

impl Shared {
    /// Stop a root's proxies without holding the owner registry lock over
    /// revocation, joins or filesystem operations.
    fn stop_and_join(&self) -> io::Result<()> {
        let (proxies, unreported) = {
            let mut state = self.state.lock();
            state.closed = true;
            let unreported = state
                .unconfirmed
                .difference(&state.reported)
                .copied()
                .collect::<Vec<_>>();
            state.reported.extend(unreported.iter().copied());
            (
                state
                    .proxies
                    .iter()
                    .map(|(pid, proxy)| (*pid, Arc::clone(proxy)))
                    .collect::<Vec<_>>(),
                unreported,
            )
        };
        for pid in unreported {
            eprintln!(
                "maos: Worker egress lease for pid {pid} remains termination_unconfirmed residue"
            );
        }
        let mut failure = None;
        // Keep every proxy in the owner map until its container termination
        // has been confirmed; root cancellation must not erase lease residue.
        // Never hold the registry lock while a proxy is stopped or joined.
        for (pid, proxy) in proxies {
            if let Err(error) = proxy.lock().stop_and_join() {
                eprintln!("maos: Worker egress proxy cleanup failed for pid {pid}: {error}");
                failure.get_or_insert(error);
            }
        }
        // Proxies remove their own Worker directories. A non-empty root is
        // intentionally left for inspection rather than making shutdown fail.
        let _ = std::fs::remove_dir(&self.run_dir);
        failure.map_or(Ok(()), Err)
    }
}

/// The `worker_egress` class's policy (Story 35.3): strict, widened only by the operator's
/// `worker_egress=<scheme>://host:port` declarations, with names resolved by the Host's bounded
/// resolver under the egress's own 10 s lookup deadline (D-35.3-04 C).
#[must_use]
pub fn worker_outbound(
    declarations: &maos_domain::outbound_declaration::Declarations,
) -> StreamPolicy {
    worker_outbound_over(
        maos_domain::outbound::OutboundPolicy::strict(),
        declarations,
    )
}

/// [`worker_outbound`] over an explicit base `flags` (what the class admits for every endpoint,
/// as `for_class`'s `flags`). A Host passes strict; a test that dials a literal loopback fixture
/// passes `allow_loopback_http()`.
#[must_use]
pub fn worker_outbound_over(
    flags: maos_domain::outbound::OutboundPolicy,
    declarations: &maos_domain::outbound_declaration::Declarations,
) -> StreamPolicy {
    use maos_domain::outbound::Allowance;
    use maos_domain::outbound_declaration::OutboundClass;
    StreamPolicy::new(
        Allowance::new(flags, declarations.for_class(OutboundClass::WorkerEgress)),
        Arc::new(crate::bounded_resolver::BoundedResolver::os(
            UPSTREAM_RESOLVE_DEADLINE,
        )),
    )
}

/// The deadline of one Worker upstream name lookup.
pub const UPSTREAM_RESOLVE_DEADLINE: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct EgressHandle(Arc<Shared>);

impl EgressHandle {
    pub fn start(
        home: PathBuf,
        log: Arc<TransparencyLogAdapter>,
        cancel: CancellationToken,
        outbound: StreamPolicy,
    ) -> io::Result<(Self, tokio::task::JoinHandle<io::Result<()>>)> {
        // Story 29.3: the write-ahead table must exist with durable commits, and attempts an owner
        // PROVEN dead left unfinished become typed unknowns, before any Worker is accepted. Neither
        // talks to a provider; an owner whose lease is held (or unknown) is left untouched, its
        // rows still pending and visible to the report.
        log.egress_attempt_init()
            .map_err(|_| io::Error::other("egress attempt journal unavailable"))?;
        let (lease, root) = take_lease_and_recover_dead_roots(&home.join("egress-leases"), &log)?;
        let run_dir = create_root_dir(&home.join("egress"), false)?;
        let shared = Arc::new(Shared {
            run_dir,
            table: Arc::new(BearerTable::default()),
            sink: Arc::new(JournalSink(log)),
            cancel,
            state: Mutex::new(OwnerState {
                closed: false,
                proxies: HashMap::new(),
                unconfirmed: HashSet::new(),
                residue: HashMap::new(),
                reported: HashSet::new(),
            }),
            outbound,
            providers: Mutex::new(default_providers()),
            budget: OnceLock::new(),
            _lease: lease,
            root,
        });
        let task_owner = Arc::clone(&shared);
        let task = tokio::spawn(async move {
            task_owner.cancel.cancelled().await;
            tokio::task::spawn_blocking(move || task_owner.stop_and_join())
                .await
                .map_err(|_| io::Error::other("egress root cleanup task panicked"))?
        });
        Ok((Self(shared), task))
    }

    /// FR13 — a quarantined Worker's bearer never verifies (`fenced` is the sender fence).
    pub fn fence_senders(&self, fenced: impl Fn(u32) -> bool + Send + Sync + 'static) {
        self.0.table.set_fence(fenced);
    }

    /// Bind the budget controller whose ledger a budgeted Worker's provider POSTs are reserved
    /// in. Set once; a second call is ignored.
    pub fn bind_budget(&self, control: Arc<BudgetControl>) {
        let _ = self.0.budget.set(control);
    }

    /// Meter `destination` as a provider endpoint of `kind` for Workers spawned from now on.
    /// Only configured endpoints are metered; a granted host is not one by answering on a path.
    pub fn bind_provider(&self, destination: EgressDestination, kind: ProviderKind) {
        let mut providers = self.0.providers.lock();
        providers.retain(|(existing, _)| *existing != destination);
        providers.push((destination, kind));
    }

    pub fn is_available(&self) -> bool {
        !self.0.cancel.is_cancelled() && !self.0.state.lock().closed
    }

    pub fn spawn(
        &self,
        pid: u32,
        spirit_id: &str,
        requested: &[EgressDestination],
        granted: &[EgressDestination],
        credential: Credential,
        ttl: Duration,
        task_ref: Option<String>,
        models: Vec<(ProviderKind, String)>,
        subject: Option<String>,
    ) -> io::Result<WorkerEgress> {
        let metering = Metering {
            task_ref,
            models,
            subject,
        };
        let policy = Allowlist::intersect(requested, granted);
        self.lease(
            pid,
            spirit_id,
            policy,
            ttl,
            metering,
            |run_dir, table, usage| {
                ProxyGuard::bind(
                    run_dir,
                    ProxyConfig {
                        spirit_pid: pid,
                        spirit_id: spirit_id.to_owned(),
                        table,
                        credential,
                        sink: self.0.sink.clone(),
                        usage: Some(usage),
                        limits: Limits::default(),
                        outbound: self.0.outbound.clone(),
                    },
                )
            },
        )
    }

    /// The proxy of a foreign agent's run (Story 38.5): every request is decided by the profile's gate, and the
    /// run's frame stream is served on the same socket. Metered and owned as a Worker's proxy is. A run with no
    /// declared egress still gets one.
    pub fn spawn_foreign(
        &self,
        pid: u32,
        spirit_id: &str,
        egress: &[EgressDestination],
        profile: ForeignProfile,
        ttl: Duration,
        metering: Metering,
    ) -> io::Result<WorkerEgress> {
        let policy = Allowlist::intersect(egress, egress);
        self.lease(
            pid,
            spirit_id,
            policy,
            ttl,
            metering,
            |run_dir, table, usage| {
                ProxyGuard::bind_foreign(
                    run_dir,
                    ForeignConfig {
                        spirit_pid: pid,
                        spirit_id: spirit_id.to_owned(),
                        table,
                        usage: Some(usage),
                        limits: Limits::default(),
                        outbound: self.0.outbound.clone(),
                    },
                    profile,
                )
            },
        )
    }

    /// Mint `pid`'s bearer over `policy`, start its proxy with `bind` and record the lease.
    fn lease(
        &self,
        pid: u32,
        spirit_id: &str,
        policy: Allowlist,
        ttl: Duration,
        metering: Metering,
        bind: impl FnOnce(&Path, Arc<BearerTable>, Arc<dyn UsageSink>) -> io::Result<ProxyGuard>,
    ) -> io::Result<WorkerEgress> {
        let mut state = self.0.state.lock();
        if state.closed || self.0.cancel.is_cancelled() {
            return Err(io::Error::other("egress root is stopped"));
        }
        // A budgeted Worker (`subject`, the class name the daemon bound) must have a controller to
        // be held to: otherwise its spend would be unenforceable, so it never starts.
        let binding = match metering.subject {
            None => None,
            Some(subject) => Some(Binding {
                subject,
                control: Arc::clone(self.0.budget.get().ok_or_else(|| {
                    io::Error::other("a budgeted Worker has no budget controller bound")
                })?),
            }),
        };
        if state.proxies.contains_key(&pid) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Worker egress is already bound",
            ));
        }
        let bearer = self.0.table.mint(pid, spirit_id, Arc::new(policy), ttl)?;
        // Bound to this Worker's PID, task and daemon-bound models here; neither the request nor
        // the reply selects an actor or a model.
        let meter = WorkerMeter::new(
            Arc::clone(&self.0.sink.0),
            pid,
            metering.task_ref,
            self.0.providers.lock().clone(),
            metering.models,
            self.0.root,
        );
        let usage: Arc<dyn UsageSink> = Arc::new(match binding {
            Some(binding) => meter.with_budget(binding),
            None => meter,
        });
        let guard = match bind(&self.0.run_dir, Arc::clone(&self.0.table), usage) {
            Ok(guard) => guard,
            Err(error) => {
                self.0.table.revoke(pid);
                return Err(error);
            }
        };
        let socket = guard.socket_path().to_owned();
        let proxy = Arc::new(Mutex::new(guard));
        state.proxies.insert(pid, Arc::clone(&proxy));
        Ok(WorkerEgress {
            pid,
            bearer,
            socket,
            proxy,
            owner: Arc::clone(&self.0),
            finished: false,
        })
    }

    /// `container` is gone: the lease [`WorkerEgress::retain`] kept for it is released.
    pub fn release_residue(&self, container: &str) {
        let mut state = self.0.state.lock();
        let Some((pid, proxy)) = state.residue.remove(container) else {
            return;
        };
        if state
            .proxies
            .get(&pid)
            .is_some_and(|bound| Arc::ptr_eq(bound, &proxy))
        {
            state.proxies.remove(&pid);
            state.unconfirmed.remove(&pid);
            state.reported.remove(&pid);
        }
    }

    /// The pids that hold a lease.
    #[must_use]
    pub fn leased(&self) -> Vec<u32> {
        self.0.state.lock().proxies.keys().copied().collect()
    }
}

/// Who one lease's spend is booked on.
pub struct Metering {
    pub task_ref: Option<String>,
    /// The daemon-bound model of each provider kind.
    pub models: Vec<(ProviderKind, String)>,
    /// The budget subject, when the daemon has an entry for it.
    pub subject: Option<String>,
}

/// The binding's secret lease. No Debug/Display or serialization implementation.
pub struct WorkerEgress {
    pid: u32,
    bearer: String,
    socket: PathBuf,
    proxy: Proxy,
    owner: Arc<Shared>,
    finished: bool,
}

impl WorkerEgress {
    pub fn bearer(&self) -> &str {
        &self.bearer
    }
    pub fn socket_path(&self) -> &Path {
        &self.socket
    }

    /// A fail-closed hook for a stop whose termination stays unconfirmed:
    /// revoke the bearer now and mark the lease root-owned residue, before
    /// the binding (blocked on a held pipe) can ever reach `finish`.
    pub fn revoker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let (owner, pid) = (Arc::clone(&self.owner), self.pid);
        Arc::new(move || retain_unconfirmed(&owner, pid))
    }

    /// Keep the run's bearer good for `ttl` from now.
    /// Whether it still was good: one that ran out is not brought back.
    #[must_use]
    pub fn renew(&self, ttl: Duration) -> bool {
        self.owner.table.renew(self.pid, ttl)
    }

    /// What keeps the run's proxy from sending anything more, without waiting for it.
    pub fn latch(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.proxy.lock().latch()
    }

    /// Close the proxy and every connection it holds, from whoever stops the run; [`Self::finish`] still releases
    /// the lease.
    pub fn stopper(&self) -> Arc<dyn Fn() + Send + Sync> {
        let proxy = Arc::clone(&self.proxy);
        Arc::new(move || {
            if let Err(error) = proxy.lock().stop_and_join() {
                eprintln!("maos: proxy cleanup failed: {error}");
            }
        })
    }

    /// [`Self::finish`] for a container not confirmed gone: [`EgressHandle::release_residue`] releases the lease once
    /// `container` is.
    pub fn retain(&mut self, container: &str) -> io::Result<()> {
        let finished = self.finish(false);
        let kept = (self.pid, Arc::clone(&self.proxy));
        self.owner
            .state
            .lock()
            .residue
            .insert(container.to_owned(), kept);
        finished
    }

    pub fn finish(&mut self, termination_confirmed: bool) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        if !termination_confirmed {
            retain_unconfirmed(&self.owner, self.pid);
        }
        let result = self.proxy.lock().stop_and_join();
        if result.is_ok() && termination_confirmed {
            let mut state = self.owner.state.lock();
            if state
                .proxies
                .get(&self.pid)
                .is_some_and(|proxy| Arc::ptr_eq(proxy, &self.proxy))
            {
                state.proxies.remove(&self.pid);
            }
        }
        result
    }
}

fn parse_lease_name(name: &str) -> Option<(u32, u64, u32)> {
    let mut parts = name.strip_suffix(".lock")?.split('-');
    let (pid, boot, root) = (parts.next()?, parts.next()?, parts.next()?);
    parts.next().is_none().then_some((
        pid.parse().ok()?,
        u64::from_str_radix(boot, 16).ok()?,
        u32::from_str_radix(root, 16).ok()?,
    ))
}

/// Take this root's exclusive lifetime lease, then finalize the attempts of every other root PROVEN
/// dead. A lease is created under a private name, LOCKED, and only then linked (never replacing) into its published
/// name, so a published lease file is never an unlocked file of a live root. A scanner finalizes a
/// root only after acquiring that very lease, and only the rows carrying that lease's root nonce:
/// a newer root of the same process and boot has its own nonce and lease and is never touched. A
/// root with no lease file is not proven dead; its rows stay pending.
fn take_lease_and_recover_dead_roots(
    dir: &Path,
    log: &TransparencyLogAdapter,
) -> io::Result<(std::fs::File, u32)> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    validate_private_dir(dir)?;
    let own = (std::process::id(), log.boot_nonce());
    // The published name is taken WITHOUT replacement (`hard_link` fails on an existing name where
    // `rename` would silently replace a live root's lease of the same process and boot on a 32-bit
    // nonce collision); a collision retries with a fresh nonce.
    let (lease, root) = 'publish: {
        for _ in 0..16 {
            let mut nonce = [0u8; 4];
            getrandom::fill(&mut nonce).map_err(io::Error::other)?;
            let root = u32::from_ne_bytes(nonce);
            let private = dir.join(format!(".private-{root:08x}"));
            let lease = match std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&private)
            {
                Ok(lease) => lease,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            };
            let published = lease
                .try_lock()
                .map_err(|_| io::Error::other("egress root lease is held"))
                .and_then(|()| {
                    std::fs::hard_link(
                        &private,
                        dir.join(format!("{}-{:016x}-{root:08x}.lock", own.0, own.1)),
                    )
                });
            let _ = std::fs::remove_file(&private);
            match published {
                Ok(()) => break 'publish (lease, root),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        return Err(io::Error::other("egress root lease name collided"));
    };
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Some((pid, boot, other)) = entry.file_name().to_str().and_then(parse_lease_name) else {
            continue;
        };
        if (pid, boot, other) == (own.0, own.1, root) {
            continue;
        }
        let Ok(file) = std::fs::OpenOptions::new().write(true).open(entry.path()) else {
            continue;
        };
        if file.try_lock().is_err() {
            continue;
        }
        log.egress_attempts_recover_owner(pid, boot, other)
            .map_err(|_| io::Error::other("egress attempt recovery failed"))?;
        let _ = std::fs::remove_file(entry.path());
    }
    Ok((lease, root))
}

fn retain_unconfirmed(owner: &Shared, pid: u32) {
    use std::io::Write as _;
    owner.table.revoke(pid);
    let report = {
        let mut state = owner.state.lock();
        state.unconfirmed.insert(pid);
        state.reported.insert(pid)
    };
    if report {
        let _ = writeln!(
            std::io::stderr(),
            "maos: Worker egress lease for pid {pid} retained as termination_unconfirmed residue"
        );
    }
}

impl Drop for WorkerEgress {
    fn drop(&mut self) {
        if let Err(error) = self.finish(false) {
            eprintln!("maos: Worker egress cleanup failed: {error}");
        }
    }
}

/// T3 custody stays outside durable MAOS_HOME. Purge reclaims absent-CID spawn
/// directories and dead-owner process roots; shared parents and live/unknown owners stay.
pub fn create_worker_state_root() -> io::Result<PathBuf> {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        let runtime_dir = PathBuf::from(runtime_dir);
        if !runtime_dir.as_os_str().is_empty() && validate_private_dir(&runtime_dir).is_ok() {
            if let Ok(root) = create_root_dir(&runtime_dir.join("maos-worker-state"), true) {
                return Ok(root);
            }
        }
    }
    create_root_dir(
        &std::env::temp_dir().join(format!(
            "maos-worker-state-{}",
            rustix::process::geteuid().as_raw()
        )),
        true,
    )
}
/// Allocate one fresh state directory beneath this process root.
pub fn create_worker_state_dir(root: &Path) -> io::Result<PathBuf> {
    validate_private_dir(root)?;
    create_private_child_dir(root, false)
}

/// Create the private child `name` of a fresh state directory.
pub fn create_worker_state_dir_named(parent: &Path, name: &str) -> io::Result<PathBuf> {
    validate_private_dir(parent)?;
    let child = parent.join(name);
    std::fs::DirBuilder::new().mode(0o700).create(&child)?;
    Ok(child)
}

/// Create a private root below `parent`, then allocate its fresh process-owned
/// child. Non-empty children are retained as evidence during cleanup.
/// Only volatile custody roots encode a creator PID; socket roots stay compact.
fn create_root_dir(parent: &Path, process_root: bool) -> io::Result<PathBuf> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)?;
    validate_private_dir(parent)?;
    create_private_child_dir(parent, process_root)
}

fn validate_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    let metadata = std::fs::symlink_metadata(path)?;
    let effective_uid = rustix::process::geteuid().as_raw();
    if !metadata.file_type().is_dir()
        || metadata.uid() != effective_uid
        || metadata.permissions().mode() & 0o7777 != 0o700
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "directory must be owned by the effective uid and mode 0700",
        ));
    }
    Ok(())
}

fn create_private_child_dir(parent: &Path, process_root: bool) -> io::Result<PathBuf> {
    for _ in 0..8 {
        let mut nonce = [0u8; 4];
        getrandom::fill(&mut nonce).map_err(io::Error::other)?;
        let nonce = u32::from_ne_bytes(nonce);
        let name = if process_root {
            format!("process-{}-{nonce:08x}", std::process::id())
        } else {
            format!("{nonce:08x}")
        };
        let path = parent.join(name);
        match std::fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no unique private directory",
    ))
}

struct JournalSink(Arc<TransparencyLogAdapter>);

#[derive(serde::Serialize)]
struct BlockPayload<'a> {
    spirit_id: &'a str,
    reason: &'a str,
}

impl RefusalSink for JournalSink {
    fn confirm(&self, refusal: &Refusal<'_>) -> io::Result<()> {
        let intent = match refusal.destination {
            Some(destination) => format!("sandbox.block.egress.{destination}"),
            None => "sandbox.block.egress.invalid-request".to_owned(),
        };
        let payload = serde_json::to_vec(&BlockPayload {
            spirit_id: refusal.spirit_id,
            reason: refusal.reason,
        })
        .map_err(io::Error::other)?;
        // The return value is the TL's confirmed LogBeforeDeliver proof. A
        // failed insert cannot return success, so the proxy cannot send a 403.
        let _confirmed = self.0.insert_frame_event(
            FrameKind::SandboxBlock,
            refusal.spirit_pid,
            None,
            &intent,
            &payload,
            FrameOrigin::Kernel,
        );
        Ok(())
    }
}
