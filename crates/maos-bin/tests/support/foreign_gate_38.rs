//! Stories 38.3 and 38.4 — the Host's gate behind a real foreign proxy: the kernel's policy table and halt
//! registry decide, the real approval store holds, the Transparency Log records, and a loopback upstream counts what
//! actually arrived.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use maos_bin::approval_hold::ApprovalHold;
use maos_bin::foreign::operation_gate::{HostGate, RunAuthority};
use maos_domain::approval_hold::HoldClock;
use maos_domain::frame::EpistemicHaltPayload;
use maos_domain::halt::{HaltId, HaltState};
use maos_domain::host_grant::EgressDestination;
use maos_domain::invariants::i1::Scope;
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::outbound::{OutboundPolicy, ResolveFailed, ResolveHost, StreamPolicy};
use maos_egress::{Allowlist, BearerTable, ForeignConfig, ForeignProfile, Limits, ProxyGuard};
use maos_kernel_core::capability::cap_policy::decision::{ApprovalClass, TrustTier};
use maos_kernel_core::capability::cap_policy::{
    ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::halt::{HaltRegistry, PendingHaltMetadata};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};

pub const PID: u32 = 41;
pub const MARKER: &str = "secret-marker-7f3a";

struct Literal;

impl ResolveHost for Literal {
    fn resolve(&self, host: &str, _: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
        host.parse().map(|ip| vec![ip]).map_err(|_| ResolveFailed)
    }
}

struct Monotonic(Instant);

impl HoldClock for Monotonic {
    fn mono_ns(&self) -> u64 {
        u64::try_from(self.0.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }
    fn wall_ns(&self) -> u64 {
        self.mono_ns()
    }
}

/// How one run is set up.
#[derive(Clone)]
pub struct Case {
    pub declared: bool,
    pub admitted: bool,
    pub approval: bool,
    pub halted: bool,
    pub live: bool,
    pub log_read_only: bool,
    pub store: bool,
    pub hold: Duration,
    /// The upstream takes the request and never answers.
    pub silent: bool,
    /// Nothing listens at the destination.
    pub closed: bool,
}

impl Default for Case {
    fn default() -> Self {
        Self {
            declared: true,
            admitted: true,
            approval: false,
            halted: false,
            live: true,
            log_read_only: false,
            store: true,
            hold: Duration::from_millis(400),
            silent: false,
            closed: false,
        }
    }
}

pub struct Rig {
    _dir: tempfile::TempDir,
    log_path: PathBuf,
    proxy: ProxyGuard,
    bearer: String,
    pub destination: EgressDestination,
    arrived: Arc<AtomicUsize>,
    pub halts: Arc<HaltRegistry>,
    pub approvals: Option<Arc<ApprovalHold>>,
    pub live: Arc<AtomicBool>,
    pub turn: Arc<AtomicU64>,
    pub gate: Arc<HostGate>,
    log_read_only: bool,
}

/// A loopback upstream that counts the requests that reached it.
fn upstream(silent: bool) -> (EgressDestination, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let destination = format!("127.0.0.1:{}", listener.local_addr().unwrap().port())
        .try_into()
        .unwrap();
    let arrived: Arc<AtomicUsize> = Arc::default();
    let count = Arc::clone(&arrived);
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0u8; 4096];
            if stream.read(&mut buffer).is_ok_and(|read| read > 0) {
                count.fetch_add(1, Ordering::SeqCst);
                if silent {
                    kept.push(stream);
                    continue;
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            }
        }
    });
    (destination, arrived)
}

pub fn halt_id() -> HaltId {
    HaltId::new("halt-1").unwrap()
}

impl Rig {
    pub fn new(case: &Case) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let log_path = dir.path().join("log.sqlite");
        let writer = Arc::new(TransparencyLogAdapter::open(&log_path, 1).unwrap());
        let log = if case.log_read_only {
            Arc::new(TransparencyLogAdapter::open_read_only(&log_path).unwrap())
        } else {
            Arc::clone(&writer)
        };
        let approvals = case.store.then(|| {
            ApprovalHold::open(
                writer,
                Arc::new(Monotonic(Instant::now())),
                1,
                Box::new(|pid| (pid == PID).then(|| ("agent".to_owned(), 1, 1))),
            )
            .unwrap()
        });
        let (mut destination, arrived) = upstream(case.silent);
        if case.closed {
            let free = TcpListener::bind("127.0.0.1:0").unwrap();
            destination.port = free.local_addr().unwrap().port();
        }

        let policy = Arc::new(PolicyTable::new());
        let mut inner = PolicyTableInner::default();
        inner
            .trust_tier_floor
            .insert(TrustTier::Verified, SandboxTier::T0);
        if case.admitted {
            inner.manifest_scopes.insert(
                PID,
                ManifestCapabilityScope {
                    scopes: vec![Scope::NetHttps {
                        domain: destination.host.clone(),
                    }],
                    declared_tier: SandboxTier::T3,
                    trust_tier: TrustTier::Verified,
                },
            );
        }
        if case.approval {
            inner
                .operator_policy
                .per_capability_approval
                .insert("net.https".into(), ApprovalClass::Interactive);
        }
        policy.update(inner);

        let halts = Arc::new(HaltRegistry::new());
        if case.halted {
            halts
                .insert_pending_with_metadata(
                    halt_id(),
                    HaltState::PendingResolution,
                    PendingHaltMetadata {
                        spirit_pid: PID,
                        spirit_id: "agent".into(),
                        payload: EpistemicHaltPayload {
                            halt_id: "halt-1".into(),
                            tag: "test".into(),
                            value: 0.0,
                            threshold: None,
                            policy_id: String::new(),
                            derived_from: String::new(),
                        },
                        fired_ns: 0,
                    },
                )
                .unwrap();
        }
        let live = Arc::new(AtomicBool::new(case.live));
        let turn = Arc::new(AtomicU64::new(0));
        let gate = Arc::new(HostGate::new(RunAuthority {
            task: Default::default(),
            run_id: "r1".into(),
            spirit_pid: PID,
            log,
            policy,
            halts: Arc::clone(&halts),
            live: Arc::clone(&live),
            turn: Arc::clone(&turn),
            approvals: approvals.clone(),
            hold: case.hold,
            scope: if case.declared {
                vec![destination.clone()]
            } else {
                Vec::new()
            },
            witnesses: Vec::new(),
            sequence: Default::default(),
        }));
        let kept = Arc::clone(&gate);

        let table = Arc::new(BearerTable::default());
        let allowed = std::slice::from_ref(&destination);
        let bearer = table
            .mint(
                PID,
                "agent",
                Arc::new(Allowlist::intersect(allowed, allowed)),
                Duration::from_secs(60),
            )
            .unwrap();
        let proxy = ProxyGuard::bind_foreign(
            dir.path(),
            ForeignConfig {
                spirit_pid: PID,
                spirit_id: "agent".into(),
                table,
                usage: None,
                limits: Limits::default(),
                outbound: StreamPolicy::new(
                    OutboundPolicy::strict().allow_loopback_http(),
                    Arc::new(Literal),
                ),
            },
            ForeignProfile::new(gate, Vec::new()),
        )
        .unwrap();
        Self {
            _dir: dir,
            log_path,
            proxy,
            bearer,
            destination,
            arrived,
            halts,
            approvals,
            live,
            turn,
            log_read_only: case.log_read_only,
            gate: kept,
        }
    }

    /// Send a POST whose path, header and body all carry the marker, then `body`; the reply arrives on the handle.
    pub fn post(&self, body: &str) -> JoinHandle<String> {
        let mut socket = UnixStream::connect(self.proxy.socket_path()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let destination = self.destination.clone();
        let body = format!("{MARKER}{body}");
        write!(
            socket,
            "POST /{destination}/{MARKER}?q={MARKER} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nX-Note: {MARKER}\r\nContent-Length: {}\r\n\r\n{body}",
            self.bearer,
            body.len()
        )
        .unwrap();
        std::thread::spawn(move || {
            let mut reply = String::new();
            let _ = socket.read_to_string(&mut reply);
            reply
        })
    }

    /// A request with a credential that is not the run's.
    pub fn unauthenticated(&self) -> String {
        let mut socket = UnixStream::connect(self.proxy.socket_path()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        write!(
            socket,
            "GET /{}/x HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\n\r\n",
            self.destination,
            "0".repeat(64)
        )
        .unwrap();
        let mut reply = String::new();
        let _ = socket.read_to_string(&mut reply);
        reply
    }

    /// Make the log take its time with every departure row.
    pub fn slow_departures(&self) {
        rusqlite::Connection::open(&self.log_path)
            .unwrap()
            .execute_batch(
                "CREATE VIEW slow AS WITH RECURSIVE c(x) AS
                   (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 6000000) SELECT count(*) AS n FROM c;
                 CREATE TRIGGER slow_rows BEFORE INSERT ON transparency_log
                 WHEN NEW.intent LIKE '%:dispatched' BEGIN SELECT n FROM slow; END;",
            )
            .unwrap();
    }

    /// Make the log refuse every new row, or take them again.
    pub fn refuse_rows(&self, refuse: bool) {
        rusqlite::Connection::open(&self.log_path)
            .unwrap()
            .execute_batch(if refuse {
                "CREATE TRIGGER no_rows BEFORE INSERT ON transparency_log
                 BEGIN SELECT RAISE(ABORT, 'no'); END;"
            } else {
                "DROP TRIGGER no_rows;"
            })
            .unwrap();
    }

    pub fn arrived(&self) -> usize {
        self.arrived.load(Ordering::SeqCst)
    }

    /// `(intent, fields)` of every operation row so far.
    pub fn rows(&self) -> Vec<(String, serde_json::Value)> {
        TransparencyLogAdapter::open_read_only(&self.log_path)
            .unwrap()
            .query_frames(FrameFilter::default())
            .unwrap()
            .into_iter()
            .filter(|row| row.intent.starts_with("foreign."))
            .map(|row| {
                (
                    row.intent,
                    serde_json::from_slice(&row.payload_redacted).unwrap(),
                )
            })
            .collect()
    }

    pub fn stop(mut self) {
        // A proxy that could not record a refusal latches, and says so when it stops.
        assert_eq!(self.proxy.stop_and_join().is_err(), self.log_read_only);
    }
}

/// Wait up to five seconds for `ready`.
pub fn until<T>(mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}
