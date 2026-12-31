#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

//! Story 38.3 — the Host's gate behind a real foreign proxy: the kernel's policy table and halt registry decide,
//! the Transparency Log records, and a loopback upstream counts what actually arrived.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use maos_bin::foreign::operation_gate::{HostGate, RunAuthority};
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

const PID: u32 = 41;
const MARKER: &str = "secret-marker-7f3a";

struct Literal;

impl ResolveHost for Literal {
    fn resolve(&self, host: &str, _: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
        host.parse().map(|ip| vec![ip]).map_err(|_| ResolveFailed)
    }
}

/// A loopback upstream that counts the requests that reached it.
fn upstream() -> (EgressDestination, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let destination = format!("127.0.0.1:{}", listener.local_addr().unwrap().port())
        .try_into()
        .unwrap();
    let arrived: Arc<AtomicUsize> = Arc::default();
    let count = Arc::clone(&arrived);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0u8; 4096];
            if stream.read(&mut buffer).is_ok_and(|read| read > 0) {
                count.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            }
        }
    });
    (destination, arrived)
}

/// How one run is set up.
struct Case {
    declared: bool,
    admitted: bool,
    approval: bool,
    halted: bool,
    live: bool,
    log_read_only: bool,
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
        }
    }
}

struct Ran {
    reply: String,
    arrived: usize,
    /// `(intent, fields)` of every operation row.
    rows: Vec<(String, serde_json::Value)>,
}

fn run(case: &Case) -> Ran {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("log.sqlite");
    let writer = TransparencyLogAdapter::open(&path, 1).unwrap();
    let log = Arc::new(if case.log_read_only {
        TransparencyLogAdapter::open_read_only(&path).unwrap()
    } else {
        writer
    });
    let (destination, arrived) = upstream();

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
                HaltId::new("halt-1").unwrap(),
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
    let gate = Arc::new(HostGate::new(RunAuthority {
        run_id: "r1".into(),
        spirit_pid: PID,
        log: Arc::clone(&log),
        policy,
        halts,
        live: Arc::new(AtomicBool::new(case.live)),
        scope: if case.declared {
            vec![destination.clone()]
        } else {
            Vec::new()
        },
        witnesses: Vec::new(),
    }));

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
    let mut proxy = ProxyGuard::bind_foreign(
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
    let reply = send(proxy.socket_path(), &destination, &bearer);
    // A proxy that could not record a refusal latches, and says so when it stops.
    assert_eq!(proxy.stop_and_join().is_err(), case.log_read_only);

    let rows = TransparencyLogAdapter::open_read_only(&path)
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
        .collect();
    Ran {
        reply,
        arrived: arrived.load(Ordering::SeqCst),
        rows,
    }
}

/// A POST whose path, header and body all carry the marker.
fn send(socket: &Path, destination: &EgressDestination, bearer: &str) -> String {
    let mut socket = UnixStream::connect(socket).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        socket,
        "POST /{destination}/{MARKER}?q={MARKER} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {bearer}\r\nX-Note: {MARKER}\r\nContent-Length: {}\r\n\r\n{MARKER}",
        MARKER.len()
    )
    .unwrap();
    let mut reply = String::new();
    let _ = socket.read_to_string(&mut reply);
    reply
}

fn no_row_holds_agent_text(ran: &Ran) {
    for (intent, fields) in &ran.rows {
        let text = format!("{intent} {fields}");
        assert!(!text.contains(MARKER), "{text}");
    }
}

#[test]
fn an_allowed_request_is_decided_dispatched_and_settled_under_one_operation_id() {
    let ran = run(&Case::default());
    assert!(ran.reply.starts_with("HTTP/1.1 200"), "{}", ran.reply);
    assert_eq!(ran.arrived, 1);
    let states: Vec<&str> = ran.rows.iter().map(|(intent, _)| intent.as_str()).collect();
    assert_eq!(
        states,
        [
            "foreign.r1.op.1:decided",
            "foreign.r1.op.1:dispatched",
            "foreign.r1.op.1:settled",
        ]
    );
    let id = ran.rows[0].1["operation_id"].as_str().unwrap().to_owned();
    assert_eq!((id.len(), id.matches('-').count()), (36, 4), "{id}");
    assert!(ran.rows.iter().all(|(_, row)| row["operation_id"] == *id));
    let decided = &ran.rows[0].1;
    assert_eq!(decided["method"], "POST");
    assert_eq!(decided["kind"], "net_http");
    assert_eq!(decided["scope_entry"], 0);
    assert_eq!(decided["body_len"], MARKER.len());
    assert!(decided["authority"]
        .as_str()
        .unwrap()
        .starts_with("127.0.0.1:"));
    no_row_holds_agent_text(&ran);
}

#[test]
fn each_refusal_has_its_code_reaches_nothing_and_leaves_one_row() {
    for (case, code) in [
        (
            Case {
                live: false,
                ..Case::default()
            },
            "foreign_run_not_live",
        ),
        (
            Case {
                declared: false,
                ..Case::default()
            },
            "foreign_scope_denied",
        ),
        (
            Case {
                admitted: false,
                ..Case::default()
            },
            "foreign_policy_denied",
        ),
        (
            Case {
                halted: true,
                ..Case::default()
            },
            "foreign_halt_active",
        ),
        (
            Case {
                approval: true,
                ..Case::default()
            },
            "foreign_approval_required",
        ),
    ] {
        let ran = run(&case);
        assert!(
            ran.reply.starts_with("HTTP/1.1 403") && ran.reply.ends_with(code),
            "{code}: {}",
            ran.reply
        );
        assert_eq!(ran.arrived, 0, "{code}");
        assert_eq!(ran.rows.len(), 1, "{code}: {:?}", ran.rows);
        assert_eq!(ran.rows[0].0, "foreign.r1.op.1:refused");
        assert_eq!(ran.rows[0].1["code"], code);
        no_row_holds_agent_text(&ran);
    }
}

/// The decision is in the log before anything can leave: with no log, nothing does.
#[test]
fn an_unwritable_log_sends_nothing() {
    let ran = run(&Case {
        log_read_only: true,
        ..Case::default()
    });
    assert_eq!(ran.arrived, 0);
    assert!(!ran.reply.starts_with("HTTP/1.1 200"), "{}", ran.reply);
    assert!(ran.rows.is_empty(), "{:?}", ran.rows);
}
