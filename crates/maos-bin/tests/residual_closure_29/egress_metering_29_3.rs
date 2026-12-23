//! Story 29.3 (R3) — Worker egress metering residuals, through the production wiring: the real
//! `EgressHandle`, per-Worker proxies, daemon credential injection, the disk-backed Transparency
//! Log, a loopback provider fixture that counts requests itself, the real `maosctl audit
//! cost-reconcile` reader and the real 24.6 `GuardedProvider` over its durable ledger. No Worker
//! CLI, paid provider or hosted service is involved.
//!
//! A crash is a real SIGKILL of a child daemon (this test binary re-executed), taken at a
//! fixture-controlled barrier: the peer has received the full request and holds its reply.
//!
//! Plants (NOT applied here; one batch from green, restore by hash):
//! * **P1** `proxy.rs`: confirm the write-ahead record AFTER `connection.send`. Red:
//!   `predispatch_pending_row_is_durable_before_the_first_request_byte`.
//! * **P2** `egress_usage.rs`, `WorkerMeter::open`: swallow the begin error (`.ok()`). Red:
//!   `predispatch_failed_confirmation_dispatches_nothing_and_is_typed`.
//! * **P3** `egress.rs`, `start`: skip `egress_attempts_recover`. Red:
//!   `restart_crash_after_dispatch_is_one_typed_unknown_per_attempt_and_never_resent`.
//! * **P4** `egress_attempt.rs`, `egress_attempt_settle`: delete the pending row outside the settlement
//!   transaction (split commit). Red:
//!   `restart_settlement_is_atomic_across_the_crash_cut`.
//! * **P5** `egress_attempt.rs`, recovery: drop the owner check. Red: `restart_settlement_is_atomic_across_the_crash_cut` (live owner).
//! * **P6** `egress_usage.rs`, `Ticket::frame`: one provider-global model for every Worker. Red:
//!   `binding_each_worker_is_priced_by_its_daemon_bound_model_not_the_reply`.
//! * **P7** `egress_usage.rs`, `Ticket::frame`: keep the legacy `unpriced` flag on a bound frame.
//!   Red: the same test.
//! * **P8** `egress_attempt.rs`, `settle_in`: also release the reserved 24.6 attempts on
//!   settlement. Red: `budget_worker_metering_and_recovery_never_move_the_24_6_ledger`.
//!
//! All eight were run one at a time from green and each went red at the named witness; the files
//! were restored by hash and the tree rebuilt unmutated.

use maos_bin::budget_control::{guard_providers, BudgetControl, Resolver};
use maos_bin::budget_deny::DenyPublisher;
use maos_bin::budget_policy::BudgetPolicy;
use maos_bin::{
    egress::{EgressHandle, WorkerEgress},
    egress_usage::{ModelBindings, ProviderKind},
};
use maos_domain::approval_hold::HoldClock;
use maos_domain::cost::{
    AttributionConfidence, AttributionSource, CostAttributionPayload, CostFrameBody, PrincipalRef,
    UsageFrame, UsageUnknownReason,
};
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    InferenceOptions, InferenceRequest, InferenceResponse, ProviderAttribution, StopReason,
    TokenUsage,
};
use maos_egress::Credential;
use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use maos_providers::{Provider, ProviderError};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{channel, Receiver},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const VENDOR_KEY: &str = "SYNTHETIC-VENDOR-KEY-29-3";
const PROMPT: &str = "SENTINEL-PROMPT-TEXT-29-3";
const REPLY_TEXT: &str = "SENTINEL-REPLY-TEXT-29-3";
const REPLY_MODEL: &str = "reply-claimed-model";
const REQUEST_MODEL: &str = "request-claimed-model";
const CHILD_ENV: &str = "MAOS_29_3_CHILD";
const CHILD_PID: u32 = 2931;
const CHILD_BOOT: u64 = 0x2931;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn chat(model: &str, input: u32, output: u32) -> String {
    format!(
        "{{\"model\":\"{model}\",\"text\":\"{REPLY_TEXT}\",\"usage\":{{\"prompt_tokens\":{input},\"completion_tokens\":{output}}}}}"
    )
}

// ── the loopback provider ────────────────────────────────────────────────────────────────────

/// A peer that counts requests and bytes itself. `reply: None` never answers (the crash barrier).
struct Peer {
    authority: String,
    requests: Arc<AtomicUsize>,
    bytes: Arc<AtomicUsize>,
    /// Pending rows visible to a second connection when the first request byte arrived.
    pending_at_first_byte: Arc<AtomicUsize>,
    seen: Receiver<()>,
    hold: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Peer {
    /// `db`: the log whose pending rows are sampled at the first request byte.
    fn start(reply: Option<String>, db: Option<PathBuf>, hold: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let requests = Arc::new(AtomicUsize::new(0));
        let bytes = Arc::new(AtomicUsize::new(0));
        let sampled = Arc::new(AtomicUsize::new(usize::MAX));
        let (sender, seen) = channel();
        let hold = Arc::new(AtomicBool::new(hold));
        let stop = Arc::new(AtomicBool::new(false));
        let (r, b, s, h, st) = (
            Arc::clone(&requests),
            Arc::clone(&bytes),
            Arc::clone(&sampled),
            Arc::clone(&hold),
            Arc::clone(&stop),
        );
        let sender = Mutex::new(sender);
        thread::spawn(move || {
            let sender = sender.into_inner().unwrap();
            while !st.load(Ordering::SeqCst) {
                let Ok((socket, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let (r, b, s, h, st) = (
                    Arc::clone(&r),
                    Arc::clone(&b),
                    Arc::clone(&s),
                    Arc::clone(&h),
                    Arc::clone(&st),
                );
                let (reply, db, sender) = (reply.clone(), db.clone(), sender.clone());
                thread::spawn(move || serve(socket, reply, db, r, b, s, h, st, sender));
            }
        });
        Self {
            authority,
            requests,
            bytes,
            pending_at_first_byte: sampled,
            seen,
            hold,
            stop,
        }
    }

    fn wait_requests(&self, count: usize) {
        for _ in 0..count {
            self.seen
                .recv_timeout(Duration::from_secs(20))
                .expect("the peer received the request");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn serve(
    mut socket: TcpStream,
    reply: Option<String>,
    db: Option<PathBuf>,
    requests: Arc<AtomicUsize>,
    bytes: Arc<AtomicUsize>,
    sampled: Arc<AtomicUsize>,
    hold: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    sender: std::sync::mpsc::Sender<()>,
) {
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut head = Vec::new();
    let mut first = true;
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let mut chunk = [0u8; 1];
        match socket.read(&mut chunk) {
            Ok(1) => {}
            _ => return,
        }
        if first {
            first = false;
            bytes.fetch_add(1, Ordering::SeqCst);
            if let Some(db) = &db {
                let pending = TransparencyLogAdapter::open_read_only(db)
                    .and_then(|log| log.egress_attempts_pending(0, u64::MAX))
                    .map_or(usize::MAX - 1, |rows| rows.len());
                sampled.store(pending, Ordering::SeqCst);
            }
        } else {
            bytes.fetch_add(1, Ordering::SeqCst);
        }
        head.push(chunk[0]);
    }
    let text = String::from_utf8_lossy(&head).to_ascii_lowercase();
    let length: usize = text
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |v| v.trim().parse().unwrap());
    let mut body = vec![0; length];
    if socket.read_exact(&mut body).is_err() {
        return;
    }
    bytes.fetch_add(length, Ordering::SeqCst);
    requests.fetch_add(1, Ordering::SeqCst);
    let _ = sender.send(());
    while hold.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(10));
    }
    let Some(reply) = reply else {
        // Hold the connection open: the daemon never sees a reply.
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(20));
        }
        return;
    };
    let _ = write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    );
}

// ── the daemon ───────────────────────────────────────────────────────────────────────────────

struct World {
    home: PathBuf,
    log: Arc<TransparencyLogAdapter>,
    handle: EgressHandle,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

fn db_of(home: &Path) -> PathBuf {
    home.join("xdg/maos/audit/transparency.sqlite")
}

impl World {
    fn start(home: &Path, boot: u64) -> Self {
        let db = db_of(home);
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let log = Arc::new(TransparencyLogAdapter::open(&db, boot).unwrap());
        let cancel = CancellationToken::new();
        let (handle, task) = EgressHandle::start(
            home.join("run"),
            Arc::clone(&log),
            cancel.clone(),
            maos_bin::egress::worker_outbound_over(
                maos_domain::outbound::OutboundPolicy::strict().allow_loopback_http(),
                &maos_domain::outbound_declaration::Declarations::default(),
            ),
        )
        .unwrap();
        Self {
            home: home.to_owned(),
            log,
            handle,
            cancel,
            task,
        }
    }

    fn lease(
        &self,
        pid: u32,
        authority: &str,
        kind: ProviderKind,
        models: Vec<(ProviderKind, String)>,
    ) -> WorkerEgress {
        self.handle
            .bind_provider(authority.to_owned().try_into().unwrap(), kind);
        let allowed = authority.to_owned().try_into().unwrap();
        self.handle
            .spawn(
                pid,
                &format!("worker-{pid}"),
                std::slice::from_ref(&allowed),
                std::slice::from_ref(&allowed),
                Credential::Bearer(VENDOR_KEY.into()),
                Duration::from_secs(120),
                Some(format!("topology:{pid}")),
                models,
                None,
            )
            .unwrap()
    }

    fn frames(
        &self,
        kind: FrameKind,
    ) -> Vec<maos_kernel_core::iac::transparency_log::TransparencyLogEntry> {
        self.log
            .query_frames(FrameFilter {
                kind: Some(kind),
                ..Default::default()
            })
            .unwrap()
    }

    fn costs(&self) -> Vec<(u64, u32, UsageFrame)> {
        self.frames(FrameKind::CostAttribution)
            .into_iter()
            .map(|row| {
                (
                    row.boot_nonce,
                    row.spirit_pid,
                    serde_json::from_slice(&row.payload_redacted).unwrap(),
                )
            })
            .collect()
    }

    fn pending(&self) -> usize {
        self.log.egress_attempts_pending(0, u64::MAX).unwrap().len()
    }

    fn all_text(&self) -> String {
        let mut text = String::new();
        for row in self.log.query_frames(FrameFilter::default()).unwrap() {
            text.push_str(&String::from_utf8_lossy(&row.payload_redacted));
            text.push_str(&row.intent);
        }
        for row in self.log.egress_attempts_pending(0, u64::MAX).unwrap() {
            text.push_str(&String::from_utf8_lossy(&row.body));
        }
        text
    }

    async fn stop(self) {
        self.cancel.cancel();
        let _ = self.task.await;
    }

    fn report(&self, month: &str, pricing: &Path) -> serde_json::Value {
        report(&self.home, month, pricing)
    }
}

fn post(lease: &WorkerEgress, authority: &str, route: &str, body: &str) -> Vec<u8> {
    let mut socket = UnixStream::connect(lease.socket_path()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    write!(
        socket,
        "POST /{authority}{route} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
        lease.bearer(),
        body.len()
    )
    .unwrap();
    let mut out = Vec::new();
    let _ = socket.read_to_end(&mut out);
    out
}

fn request_body() -> String {
    format!("{{\"model\":\"{REQUEST_MODEL}\",\"messages\":[\"{PROMPT}\"]}}")
}

fn this_month() -> String {
    month_of(std::time::SystemTime::now())
}

fn month_of(time: std::time::SystemTime) -> String {
    let days = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 86_400;
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}")
}

/// The real `maosctl audit cost-reconcile`, with the database it would read as the operator.
fn report(home: &Path, month: &str, pricing: &Path) -> serde_json::Value {
    let maosctl = PathBuf::from(env!("CARGO_BIN_EXE_maos")).with_file_name("maosctl");
    assert!(
        maosctl.is_file(),
        "build maosctl first: {}",
        maosctl.display()
    );
    let output = Command::new(maosctl)
        .args(["audit", "cost-reconcile", "--month", month])
        .args(["--format", "ndjson", "--pricing"])
        .arg(pricing)
        .current_dir(root())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("xdg"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    serde_json::from_str(text.lines().next().unwrap()).unwrap()
}

fn row(report: &serde_json::Value, pid: u32) -> serde_json::Value {
    let rows: Vec<_> = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["spirit_pid"] == pid)
        .collect();
    assert_eq!(rows.len(), 1, "one report row for pid {pid}: {report}");
    rows[0].clone()
}

fn pricing_file(dir: &Path, entries: &[(&str, &str, u64, u64)]) -> PathBuf {
    let mut text = String::new();
    for (provider, model, input, output) in entries {
        text.push_str(&format!(
            "[[entries]]\nprovider = \"{provider}\"\nmodel = \"{model}\"\ninput_price_micro_per_1k = {input}\noutput_price_micro_per_1k = {output}\n\n"
        ));
    }
    let path = dir.join("pricing.toml");
    std::fs::write(&path, text).unwrap();
    path
}

fn shipped_pricing() -> PathBuf {
    root().join("xtask/provider-pricing.toml")
}

// ── the child daemon (killed at the barrier) ─────────────────────────────────────────────────

/// Re-executed by [`crash_daemon`]; a no-op in a normal run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_child_daemon() {
    let Ok(spec) = std::env::var(CHILD_ENV) else {
        return;
    };
    // home | peer authority | attempts | bound model ("-" for none)
    let parts: Vec<&str> = spec.split('|').collect();
    let (home, authority, attempts, model) = (
        PathBuf::from(parts[0]),
        parts[1].to_owned(),
        parts[2].parse::<usize>().unwrap(),
        parts[3].to_owned(),
    );
    let world = World::start(&home, CHILD_BOOT);
    let models = if model == "-" {
        Vec::new()
    } else {
        vec![(ProviderKind::Anthropic, model)]
    };
    let lease = Arc::new(world.lease(CHILD_PID, &authority, ProviderKind::Anthropic, models));
    let calls: Vec<_> = (0..attempts)
        .map(|_| {
            let (lease, authority) = (Arc::clone(&lease), authority.clone());
            thread::spawn(move || post(&lease, &authority, "/v1/chat/completions", &request_body()))
        })
        .collect();
    for call in calls {
        let _ = call.join();
    }
}

/// Start the child daemon and return it once `peer` holds `attempts` complete requests.
fn crash_daemon(home: &Path, peer: &Peer, attempts: usize, model: &str) -> Child {
    let path = format!(
        "{}::restart_child_daemon",
        module_path!().split_once("::").map_or("", |(_, rest)| rest)
    );
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", path.trim_start_matches("::"), "--nocapture"])
        .args(["--test-threads=1"])
        .env(
            CHILD_ENV,
            format!("{}|{}|{attempts}|{model}", home.display(), peer.authority),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    peer.wait_requests(attempts);
    child
}

fn kill_without_unwinding(mut child: Child) {
    // SIGKILL: no `Drop`, no stop handler, no graceful teardown.
    child.kill().unwrap();
    child.wait().unwrap();
}

// ── AC1: write before dispatch ───────────────────────────────────────────────────────────────

/// A second connection holds the SQLite write lock: the daemon's confirmation cannot commit, and
/// the peer must receive zero request bytes until it can. When bytes arrive the row is readable.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn predispatch_pending_row_is_durable_before_the_first_request_byte() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::start(dir.path(), 0x2933);
    let peer = Peer::start(Some(chat("m", 3, 4)), Some(db_of(dir.path())), false);
    let lease = world.lease(51, &peer.authority, ProviderKind::Anthropic, Vec::new());

    let blocker = rusqlite::Connection::open(db_of(dir.path())).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let authority = peer.authority.clone();
    let call = thread::spawn(move || {
        let out = post(&lease, &authority, "/v1/chat/completions", &request_body());
        (lease, out)
    });
    thread::sleep(Duration::from_millis(700));
    assert_eq!(
        peer.bytes.load(Ordering::SeqCst),
        0,
        "no request byte reaches the peer while the pending record cannot be confirmed"
    );
    blocker.execute_batch("ROLLBACK").unwrap();
    let (mut lease, out) = call.join().unwrap();
    assert!(
        out.starts_with(b"HTTP/1.1 200"),
        "dispatched once confirmed"
    );
    assert_eq!(
        peer.pending_at_first_byte.load(Ordering::SeqCst),
        1,
        "a second connection reads the pending row when the first byte arrives"
    );
    lease.finish(true).unwrap();
    assert_eq!(
        (peer.requests.load(Ordering::SeqCst), world.pending()),
        (1, 0)
    );
    assert_eq!(world.costs().len(), 1, "settled to exactly one frame");
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn predispatch_failed_confirmation_dispatches_nothing_and_is_typed() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::start(dir.path(), 0x2934);
    let peer = Peer::start(Some(chat("m", 3, 4)), None, false);
    let mut lease = world.lease(52, &peer.authority, ProviderKind::Anthropic, Vec::new());
    rusqlite::Connection::open(db_of(dir.path()))
        .unwrap()
        .execute_batch("DROP TABLE egress_attempt_pending")
        .unwrap();
    let out = post(
        &lease,
        &peer.authority,
        "/v1/chat/completions",
        &request_body(),
    );
    assert!(
        out.starts_with(b"HTTP/1.1 502"),
        "a typed refusal, not a served reply: {}",
        String::from_utf8_lossy(&out)
    );
    thread::sleep(Duration::from_millis(200));
    assert_eq!(
        (
            peer.bytes.load(Ordering::SeqCst),
            peer.requests.load(Ordering::SeqCst)
        ),
        (0, 0),
        "the peer received no request byte"
    );
    assert!(
        world.costs().is_empty(),
        "no cost frame for an undispatched attempt"
    );
    let refusals = world.frames(FrameKind::SandboxBlock);
    assert!(
        refusals
            .iter()
            .any(|row| String::from_utf8_lossy(&row.payload_redacted)
                .contains("usage-journal-unavailable")),
        "the refusal is journaled with its closed reason"
    );
    // Nothing latched and nothing was spent: with the journal restored, the same Worker's next
    // attempt dispatches exactly once.
    world.log.egress_attempt_init().unwrap();
    let again = post(
        &lease,
        &peer.authority,
        "/v1/chat/completions",
        &request_body(),
    );
    assert!(again.starts_with(b"HTTP/1.1 200"));
    lease.finish(true).unwrap();
    assert_eq!(
        (peer.requests.load(Ordering::SeqCst), world.costs().len()),
        (1, 1)
    );
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn predispatch_journal_holds_no_credential_prompt_or_reply_text() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::start(dir.path(), 0x2935);
    let peer = Peer::start(Some(chat(REPLY_MODEL, 7, 9)), None, true);
    let lease = world.lease(
        53,
        &peer.authority,
        ProviderKind::Anthropic,
        vec![(ProviderKind::Anthropic, "bound-model-a".into())],
    );
    let authority = peer.authority.clone();
    let bearer = lease.bearer().to_owned();
    let call = thread::spawn(move || {
        let out = post(&lease, &authority, "/v1/chat/completions", &request_body());
        (lease, out)
    });
    peer.wait_requests(1);
    // In flight: only the pending record exists.
    let in_flight = world.all_text();
    assert!(!in_flight.is_empty());
    peer.hold.store(false, Ordering::SeqCst);
    let (mut lease, _) = call.join().unwrap();
    lease.finish(true).unwrap();
    let settled = world.all_text();
    for text in [&in_flight, &settled] {
        for secret in [
            VENDOR_KEY,
            PROMPT,
            REPLY_TEXT,
            REPLY_MODEL,
            REQUEST_MODEL,
            bearer.as_str(),
        ] {
            assert!(!text.contains(secret), "no {secret} is persisted");
        }
        assert!(
            !text.contains("/v1/chat/completions"),
            "no route text is persisted"
        );
        assert!(
            !text.contains(&peer.authority),
            "no destination is persisted"
        );
    }
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn predispatch_only_metered_inference_is_journaled() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::start(dir.path(), 0x2936);
    let peer = Peer::start(Some("{}".into()), Some(db_of(dir.path())), false);
    // count_tokens is not an inference attempt: nothing pending when its first byte arrives.
    let mut lease = world.lease(54, &peer.authority, ProviderKind::Anthropic, Vec::new());
    let out = post(&lease, &peer.authority, "/v1/messages/count_tokens", "{}");
    assert!(out.starts_with(b"HTTP/1.1 200"));
    assert_eq!(peer.pending_at_first_byte.load(Ordering::SeqCst), 0);
    assert!(world.costs().is_empty(), "not metered");
    lease.finish(true).unwrap();
    world.stop().await;
}

/// Recorded, not a pass threshold: the extra durable commit per metered dispatch against an
/// unmetered request on the same fixture.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn predispatch_latency_of_the_extra_commit_is_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::start(dir.path(), 0x2937);
    let peer = Peer::start(Some(chat("m", 1, 1)), None, false);
    let lease = world.lease(55, &peer.authority, ProviderKind::Anthropic, Vec::new());
    let mut samples = |route: &str| {
        let mut times: Vec<u128> = (0..20)
            .map(|_| {
                let start = Instant::now();
                post(&lease, &peer.authority, route, "{}");
                start.elapsed().as_micros()
            })
            .collect();
        times.sort_unstable();
        (times[times.len() / 2], times[times.len() * 95 / 100])
    };
    let metered = samples("/v1/chat/completions");
    let unmetered = samples("/v1/messages/count_tokens");
    eprintln!(
        "29.3 dispatch latency us (median, p95): metered {metered:?} unmetered {unmetered:?}"
    );
    assert_eq!(world.costs().len(), 20, "one frame per metered attempt");
    assert_eq!(world.pending(), 0);
    world.stop().await;
}

// ── AC2: recover without reissuing ───────────────────────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_crash_after_dispatch_is_one_typed_unknown_per_attempt_and_never_resent() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(db_of(dir.path()).parent().unwrap()).unwrap();
    let peer = Peer::start(None, None, false);
    // Two concurrent attempts of one Worker (same PID, same task) when the daemon is killed.
    let child = crash_daemon(dir.path(), &peer, 2, "bound-model-a");
    kill_without_unwinding(child);
    assert_eq!(peer.requests.load(Ordering::SeqCst), 2);

    // Offline, before any restart: the unresolved attempts are already visible, as unknown.
    let pricing = shipped_pricing();
    let before = report(dir.path(), &this_month(), &pricing);
    let offline = row(&before, CHILD_PID);
    assert_eq!(
        (
            offline["usage_unknown"].clone(),
            offline["tokens_in"].clone(),
            offline["cost_micro"].clone()
        ),
        (2.into(), 0.into(), 0.into()),
        "unknown, not zero usage and not a price: {before}"
    );

    // A fresh daemon recovers; a second pass and a third start change nothing.
    let world = World::start(dir.path(), 0x2938);
    assert_eq!(world.pending(), 0, "already finalized by the start");
    let first = world.costs();
    assert_eq!(
        first.len(),
        2,
        "one typed unknown per attempt, not zero or duplicates"
    );
    let mut ids = Vec::new();
    for (boot, pid, frame) in &first {
        assert_eq!(
            (*boot, *pid),
            (CHILD_BOOT, CHILD_PID),
            "the original boot and Worker"
        );
        assert_eq!(
            frame.usage_unknown,
            Some(UsageUnknownReason::AttemptUnsettled)
        );
        assert!(
            frame.body.payload.dimensions.is_empty(),
            "no invented usage"
        );
        assert!(!frame.unpriced);
        assert_eq!(frame.body.payload.model, "bound-model-a");
        assert_eq!(frame.body.task_ref.as_deref(), Some("topology:2931"));
        ids.push(frame.attempt.clone().unwrap());
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 2, "distinct attempts on one PID and task");
    world.stop().await;
    let again = World::start(dir.path(), 0x2939);
    assert_eq!(again.costs().len(), 2, "reopening creates no second frame");
    assert_eq!(again.pending(), 0);
    let after = again.report(&this_month(), &pricing);
    assert_eq!(row(&after, CHILD_PID)["usage_unknown"], 2);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        peer.requests.load(Ordering::SeqCst),
        2,
        "recovery never resends to the provider"
    );
    again.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_after_durable_completion_keeps_the_known_result_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::start(dir.path(), 0x293a);
    let peer = Peer::start(Some(chat("m", 10, 20)), None, false);
    let mut lease = world.lease(56, &peer.authority, ProviderKind::Anthropic, Vec::new());
    post(
        &lease,
        &peer.authority,
        "/v1/chat/completions",
        &request_body(),
    );
    lease.finish(true).unwrap();
    world.stop().await;
    for boot in [0x293b, 0x293c] {
        let next = World::start(dir.path(), boot);
        let costs = next.costs();
        assert_eq!(costs.len(), 1, "the known result is retained once");
        assert_eq!(
            costs[0].2.usage_unknown, None,
            "no unknown beside a settled frame"
        );
        assert_eq!(
            costs[0]
                .2
                .body
                .payload
                .dimensions
                .values()
                .copied()
                .sum::<i64>(),
            30
        );
        assert_eq!(next.pending(), 0);
        next.stop().await;
    }
    assert_eq!(peer.requests.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_settlement_is_atomic_across_the_crash_cut() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_of(dir.path());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let owner = TransparencyLogAdapter::open(&db, 0x2941).unwrap();
    owner.egress_attempt_init().unwrap();
    let frame = |id: &str| {
        serde_json::to_vec(&UsageFrame {
            body: CostFrameBody {
                payload: CostAttributionPayload {
                    schema_version: 2,
                    timestamp_ns: 1_000,
                    spirit_pid: 9,
                    provider: "anthropic".into(),
                    model: "unavailable".into(),
                    principal: PrincipalRef::Unattributed,
                    attribution_source: AttributionSource::WriteTargetProxy,
                    attribution_confidence: AttributionConfidence::Unknown,
                    dimensions: BTreeMap::new(),
                },
                task_ref: None,
            },
            usage_unknown: Some(UsageUnknownReason::AttemptUnsettled),
            unpriced: false,
            attempt: Some(id.into()),
        })
        .unwrap()
    };
    owner
        .egress_attempt_begin("e29-live", 1, 9, 1_000, &frame("e29-live"))
        .unwrap();
    let me = std::process::id();

    // The cut: the frame insert fails inside the settlement transaction.
    let successor = TransparencyLogAdapter::open(&db, 0x2942).unwrap();
    let side = rusqlite::Connection::open(&db).unwrap();
    side.execute_batch(
        "CREATE TRIGGER cut BEFORE INSERT ON transparency_log WHEN NEW.kind = 29 \
         BEGIN SELECT RAISE(ABORT, 'cut'); END;",
    )
    .unwrap();
    assert!(successor
        .egress_attempts_recover_owner(me, 0x2941, 1)
        .is_err());
    let count = |sql: &str| -> i64 { side.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        (
            count("SELECT count(*) FROM egress_attempt_pending"),
            count("SELECT count(*) FROM transparency_log WHERE kind = 29")
        ),
        (1, 0),
        "neither change is kept: the attempt stays pending, never lost"
    );
    side.execute_batch("DROP TRIGGER cut").unwrap();
    assert_eq!(
        successor
            .egress_attempts_recover_owner(me, 0x2941, 1)
            .unwrap(),
        1
    );
    assert_eq!(
        successor
            .egress_attempts_recover_owner(me, 0x2941, 1)
            .unwrap(),
        0
    );
    assert_eq!(
        (
            count("SELECT count(*) FROM egress_attempt_pending"),
            count("SELECT count(*) FROM transparency_log WHERE kind = 29")
        ),
        (0, 1)
    );
    // A late settlement of an already recovered attempt writes nothing.
    assert!(!successor
        .egress_attempt_settle("e29-live", &frame("e29-live"))
        .unwrap());
    assert_eq!(
        count("SELECT count(*) FROM transparency_log WHERE kind = 29"),
        1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_attributes_a_recovered_attempt_to_its_dispatch_month() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_of(dir.path());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let owner = TransparencyLogAdapter::open(&db, 0x2943).unwrap();
    owner.egress_attempt_init().unwrap();
    // 2020-01-31T23:59:59Z, the last second of the month.
    let dispatch_ns = 1_580_515_199u64 * 1_000_000_000;
    let body = serde_json::to_vec(&UsageFrame {
        body: CostFrameBody {
            payload: CostAttributionPayload {
                schema_version: 2,
                timestamp_ns: dispatch_ns,
                spirit_pid: 8,
                provider: "anthropic".into(),
                model: "unavailable".into(),
                principal: PrincipalRef::Unattributed,
                attribution_source: AttributionSource::WriteTargetProxy,
                attribution_confidence: AttributionConfidence::Unknown,
                dimensions: BTreeMap::new(),
            },
            task_ref: Some("topology:8".into()),
        },
        usage_unknown: Some(UsageUnknownReason::AttemptUnsettled),
        unpriced: false,
        attempt: Some("e29-month".into()),
    })
    .unwrap();
    owner
        .egress_attempt_begin("e29-month", 1, 8, dispatch_ns, &body)
        .unwrap();
    let pricing = shipped_pricing();
    let january = |home: &Path| report(home, "2020-01", &pricing);
    let february = |home: &Path| report(home, "2020-02", &pricing);
    // Offline and unrecovered, then recovered by a successor: the same month, the same count.
    assert_eq!(row(&january(dir.path()), 8)["usage_unknown"], 1);
    assert!(february(dir.path())["rows"].as_array().unwrap().is_empty());
    let successor = TransparencyLogAdapter::open(&db, 0x2944).unwrap();
    assert_eq!(
        successor
            .egress_attempts_recover_owner(std::process::id(), 0x2943, 1)
            .unwrap(),
        1
    );
    assert_eq!(
        row(&january(dir.path()), 8)["usage_unknown"],
        1,
        "once, not twice"
    );
    assert!(february(dir.path())["rows"].as_array().unwrap().is_empty());
}

/// A forgotten identity must not reappear through recovery of an unsettled attempt.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_erasure_reaches_unsettled_attempts() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_of(dir.path());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let owner = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 0x2945).unwrap();
    owner.egress_attempt_init().unwrap();
    let body = serde_json::to_vec(&UsageFrame {
        body: CostFrameBody {
            payload: CostAttributionPayload {
                schema_version: 2,
                timestamp_ns: 5,
                spirit_pid: 6,
                provider: "anthropic".into(),
                model: "unavailable".into(),
                principal: PrincipalRef::Unattributed,
                attribution_source: AttributionSource::WriteTargetProxy,
                attribution_confidence: AttributionConfidence::Unknown,
                dimensions: BTreeMap::new(),
            },
            task_ref: Some("forgotten-task-ref".into()),
        },
        usage_unknown: Some(UsageUnknownReason::AttemptUnsettled),
        unpriced: false,
        attempt: Some("e29-erase".into()),
    })
    .unwrap();
    let with_id = |id: &str| {
        let mut value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        value["attempt"] = id.into();
        serde_json::to_vec(&value).unwrap()
    };
    for id in ["e29-erase", "e29-late"] {
        owner
            .egress_attempt_begin(id, 1, 6, 5, &with_id(id))
            .unwrap();
    }
    owner.scrub_forget_frames("forgotten-task-ref").unwrap();
    // A live ticket still holds the original text and settles AFTER the forget: the frame takes
    // its identity from the current (scrubbed) row, never from the ticket.
    assert!(owner
        .egress_attempt_settle("e29-late", &with_id("e29-late"))
        .unwrap());
    // Recovery reads the current row too.
    let successor = TransparencyLogAdapter::open(&db, 0x2946).unwrap();
    assert_eq!(
        successor
            .egress_attempts_recover_owner(std::process::id(), 0x2945, 1)
            .unwrap(),
        1
    );
    // The task identity travels codec-encoded: compare decoded values, not raw text.
    let frames: Vec<UsageFrame> = successor
        .query_frames(FrameFilter {
            kind: Some(FrameKind::CostAttribution),
            ..Default::default()
        })
        .unwrap()
        .iter()
        .map(|row| serde_json::from_slice(&row.payload_redacted).unwrap())
        .collect();
    assert_eq!(frames.len(), 2);
    for frame in &frames {
        assert_eq!(
            frame.body.task_ref.as_deref(),
            Some("[REDACTED]"),
            "the forgotten value stays forgotten ({:?})",
            frame.attempt
        );
    }
    let mut ids: Vec<_> = frames.iter().filter_map(|f| f.attempt.clone()).collect();
    ids.sort();
    assert_eq!(
        ids,
        ["e29-erase", "e29-late"],
        "both attempts are still accounted for"
    );
}

/// A second root never finalizes a live root's in-flight attempt: recovery needs proof the owner
/// is dead, and the first root's known usage is kept exactly once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_a_second_root_never_finalizes_a_live_roots_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let first = World::start(dir.path(), 0x2947);
    let peer = Peer::start(Some(chat("m", 10, 20)), None, true);
    let lease = first.lease(57, &peer.authority, ProviderKind::Anthropic, Vec::new());
    let authority = peer.authority.clone();
    let call = thread::spawn(move || {
        let out = post(&lease, &authority, "/v1/chat/completions", &request_body());
        (lease, out)
    });
    peer.wait_requests(1);
    let second = World::start(dir.path(), 0x2948);
    assert_eq!(
        (second.pending(), second.costs().len()),
        (1, 0),
        "the live root's attempt is untouched and still visible as pending"
    );
    peer.hold.store(false, Ordering::SeqCst);
    let (mut lease, out) = call.join().unwrap();
    assert!(out.starts_with(b"HTTP/1.1 200"));
    lease.finish(true).unwrap();
    let costs = first.costs();
    assert_eq!(costs.len(), 1, "one frame, kept exactly once");
    assert_eq!(
        costs[0].2.usage_unknown, None,
        "the known usage, not an unknown"
    );
    assert_eq!(first.pending(), 0);
    second.stop().await;
    first.stop().await;
}

/// The pending body passes the log's redaction before the first durable write.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn predispatch_pending_body_is_redacted_before_the_first_durable_write() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_of(dir.path());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let log = TransparencyLogAdapter::open(&db, 0x2949).unwrap();
    log.egress_attempt_init().unwrap();
    let secret = "sk-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let upper_hex = "ABCDEF0123456789ABCDEF0123456789ABCDEF01";
    log.egress_attempt_begin(
        "e29-redact",
        1,
        3,
        3,
        format!("{{\"model\":\"{secret}\",\"x\":\"{upper_hex}\"}}").as_bytes(),
    )
    .unwrap();
    let raw = rusqlite::Connection::open(&db)
        .unwrap()
        .query_row("SELECT body FROM egress_attempt_pending", [], |r| {
            r.get::<_, Vec<u8>>(0)
        })
        .unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains(secret));
    assert!(
        !String::from_utf8_lossy(&raw).contains(upper_hex),
        "an upper-case hex run is token-shaped too"
    );
    assert!(row_pending_text(&log).iter().all(|t| !t.contains(secret)));
}

fn row_pending_text(log: &TransparencyLogAdapter) -> Vec<String> {
    log.egress_attempts_pending(0, u64::MAX)
        .unwrap()
        .into_iter()
        .map(|row| String::from_utf8_lossy(&row.body).into_owned())
        .collect()
}

/// Adjacent months never both claim an attempt dispatched at the boundary instant.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_a_boundary_instant_belongs_to_exactly_one_month() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_of(dir.path());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let log = TransparencyLogAdapter::open(&db, 0x294a).unwrap();
    log.egress_attempt_init().unwrap();
    // 2020-02-01T00:00:00Z, the first instant of February.
    let boundary = 1_580_515_200u64 * 1_000_000_000;
    let frame = |id: &str, tokens: i64| {
        let mut dimensions = BTreeMap::new();
        if tokens > 0 {
            dimensions.insert(maos_domain::cost::CostDimension::TokensIn, tokens);
        }
        serde_json::to_vec(&UsageFrame {
            body: CostFrameBody {
                payload: CostAttributionPayload {
                    schema_version: 2,
                    timestamp_ns: boundary,
                    spirit_pid: 8,
                    provider: "anthropic".into(),
                    model: "unavailable".into(),
                    principal: PrincipalRef::Unattributed,
                    attribution_source: AttributionSource::WriteTargetProxy,
                    attribution_confidence: AttributionConfidence::Unknown,
                    dimensions,
                },
                task_ref: None,
            },
            usage_unknown: (tokens == 0).then_some(UsageUnknownReason::AttemptUnsettled),
            unpriced: tokens > 0,
            attempt: Some(id.into()),
        })
        .unwrap()
    };
    log.egress_attempt_begin("e29-open", 1, 8, boundary, &frame("e29-open", 0))
        .unwrap();
    log.egress_attempt_begin("e29-done", 1, 8, boundary, &frame("e29-done", 0))
        .unwrap();
    assert!(log
        .egress_attempt_settle("e29-done", &frame("e29-done", 5))
        .unwrap());
    let pricing = shipped_pricing();
    let january = report(dir.path(), "2020-01", &pricing);
    assert!(january["rows"].as_array().unwrap().is_empty(), "{january}");
    let february = row(&report(dir.path(), "2020-02", &pricing), 8);
    assert_eq!(
        (
            february["usage_unknown"].clone(),
            february["tokens_in"].clone()
        ),
        (1.into(), 5.into())
    );
}

// ── AC3: trusted pricing ─────────────────────────────────────────────────────────────────────

#[test]
fn binding_configuration_is_validated_and_exact() {
    let grant = |extra: &str| {
        format!("[[grant]]\nattested_image = \"img\"\nsigning_key_id = \"key\"\n{extra}\n")
    };
    let ok = ModelBindings::parse(&grant(
        "[grant.egress_models]\nanthropic = \"bound-model-a\"",
    ))
    .unwrap();
    assert_eq!(
        ok.resolve("img", "key"),
        vec![(ProviderKind::Anthropic, "bound-model-a".to_owned())]
    );
    assert!(
        ok.resolve("img", "other-key").is_empty(),
        "exact key, no wildcard"
    );
    assert!(
        ok.resolve("other-img", "key").is_empty(),
        "exact key, no wildcard"
    );
    assert!(ModelBindings::parse(&grant(""))
        .unwrap()
        .resolve("img", "key")
        .is_empty());
    let long = "m".repeat(129);
    for bad in [
        "[grant.egress_models]\nunknown = \"m\"".to_owned(),
        "[grant.egress_models]\nanthropic = \"has space\"".to_owned(),
        // A URI or userinfo form is not a model.
        "[grant.egress_models]\nanthropic = \"https://user:pass@host\"".to_owned(),
        "[grant.egress_models]\nanthropic = \"user@host\"".to_owned(),
        "[grant.egress_models]\nanthropic = \"a/b\"".to_owned(),
        "[grant.egress_models]\nanthropic = \"\"".to_owned(),
        format!("[grant.egress_models]\nanthropic = \"{long}\""),
        "[grant.egress_models]\nanthropic = 7".to_owned(),
        "egress_models = \"claude\"".to_owned(),
        // Credential-shaped labels are not models.
        "[grant.egress_models]\nanthropic = \"sk-ABCDEFGHIJKLMNOPQRSTUVWX\"".to_owned(),
        "[grant.egress_models]\nanthropic = \"0123456789abcdef0123456789abcdef\"".to_owned(),
        "[grant.egress_models]\nanthropic = \"0123456789ABCDEF0123456789ABCDEF\"".to_owned(),
        "[grant.egress_models]\nanthropic = \"0123456789aBcDeF0123456789AbCdEf0\"".to_owned(),
    ] {
        assert!(
            ModelBindings::parse(&grant(&bad)).is_err(),
            "rejected: {bad}"
        );
    }
    // A malformed file is refused with a fixed reason and never echoes its source text.
    let secret = "sk-ABCDEFGHIJKLMNOPQRSTUVWX";
    let broken = grant(&format!("[grant.egress_models]\nanthropic = \"{secret}"));
    for reason in [
        ModelBindings::parse(&broken).unwrap_err(),
        maos_bin::worker_spawn::parse_host_grants_toml(&broken).unwrap_err(),
    ] {
        assert!(
            !reason.contains(secret) && !reason.contains("anthropic"),
            "{reason}"
        );
    }
    // Duplicate and ambiguous keys reject the whole set.
    let twice = format!(
        "{}{}",
        grant("[grant.egress_models]\nanthropic = \"a\""),
        grant("[grant.egress_models]\nopenai = \"b\"")
    );
    assert!(ModelBindings::parse(&twice).is_err());
    // A duplicate key rejects the set even when the FIRST grant of the key carries no binding:
    // admission picks that grant, so the second must not supply the model.
    let unbound_first = format!(
        "{}{}",
        grant(""),
        grant("[grant.egress_models]\nanthropic = \"bound-model-a\"")
    );
    assert!(ModelBindings::parse(&unbound_first).is_err());
}

/// The binding comes from the verified launch and from the SAME read as its grant.
#[test]
fn binding_admission_uses_the_verified_launch_identity_and_one_read() {
    use maos_bin::worker_spawn::{bound_models, read_host_grants};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grants.toml");
    let grants = |model: &str| {
        format!(
            "[[grant]]\nattested_image = \"codex\"\nsigning_key_id = \"Vendor\"\n\
             [grant.egress_models]\nanthropic = \"{model}\"\n"
        )
    };
    std::fs::write(&path, grants("bound-model-a")).unwrap();
    std::env::set_var("MAOS_HOST_GRANTS", &path);
    let (allowlist, text) = read_host_grants();
    // The file is swapped after the single read: the admitted grant keeps its own binding.
    std::fs::write(&path, grants("swapped-model-b")).unwrap();
    std::env::remove_var("MAOS_HOST_GRANTS");
    let bound = |image: &str, key: &str, verified: &str| {
        bound_models(&allowlist, text.as_deref(), image, key, verified)
    };
    assert_eq!(
        bound("codex", "Vendor", "codex"),
        vec![(ProviderKind::Anthropic, "bound-model-a".to_owned())]
    );
    assert!(
        bound("codex", "Vendor", "some-other-cli").is_empty(),
        "the verified launch is not the grant's image"
    );
    assert!(
        bound("codex", "Other-Publisher", "codex").is_empty(),
        "no admitted grant, no binding"
    );
    // Two publishers granted the same command: the manifest's author would pick the grant and its
    // model, so neither is priced.
    let two = format!(
        "{}[[grant]]\nattested_image = \"codex\"\nsigning_key_id = \"Rival\"\n\
         [grant.egress_models]\nanthropic = \"rival-model-b\"\n",
        grants("bound-model-a")
    );
    std::fs::write(&path, &two).unwrap();
    std::env::set_var("MAOS_HOST_GRANTS", &path);
    let (allowlist2, text2) = read_host_grants();
    std::env::remove_var("MAOS_HOST_GRANTS");
    for key in ["Vendor", "Rival"] {
        assert!(
            bound_models(&allowlist2, text2.as_deref(), "codex", key, "codex").is_empty(),
            "{key}: two candidate grants for one command are unpriced"
        );
    }
    // A grants file over the cap is refused (built-in grants only), never read whole.
    std::fs::write(&path, vec![b'#'; 2 * 1024 * 1024]).unwrap();
    std::env::set_var("MAOS_HOST_GRANTS", &path);
    let (_, oversized) = read_host_grants();
    std::env::remove_var("MAOS_HOST_GRANTS");
    assert!(oversized.is_none(), "an oversized grants file is refused");
}

/// Recovery acts on the rows of the root whose lease it acquired, never a newer root of the same
/// process and boot; a published lease is always locked by its live root.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_recovery_touches_only_the_rows_of_the_lease_it_acquired() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_of(dir.path());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let log = TransparencyLogAdapter::open(&db, 0x294b).unwrap();
    log.egress_attempt_init().unwrap();
    let frame = |id: &str| {
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 2, "timestamp_ns": 1, "spirit_pid": 4, "provider": "anthropic",
            "model": "unavailable", "principal": {"kind": "Unattributed"},
            "attribution_source": "write_target_proxy", "attribution_confidence": "unknown",
            "dimensions": {}, "usage_unknown": "attempt_unsettled", "attempt": id
        }))
        .unwrap()
    };
    // Two roots of one process and boot: the older one is closed, the newer one is live.
    log.egress_attempt_begin("e29-old", 1, 4, 1, &frame("e29-old"))
        .unwrap();
    log.egress_attempt_begin("e29-new", 2, 4, 2, &frame("e29-new"))
        .unwrap();
    let me = std::process::id();
    assert_eq!(log.egress_attempts_recover_owner(me, 0x294b, 1).unwrap(), 1);
    let pending = log.egress_attempts_pending(0, u64::MAX).unwrap();
    assert_eq!(
        pending
            .iter()
            .map(|row| row.attempt_id.as_str())
            .collect::<Vec<_>>(),
        ["e29-new"],
        "the newer root's attempt is untouched"
    );
    // Published leases are locked by their live roots; nothing private is left behind.
    let world = World::start(dir.path(), 0x294c);
    let leases = dir.path().join("run/egress-leases");
    let mut published = 0;
    for entry in std::fs::read_dir(&leases).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        assert!(
            !name.starts_with(".private-"),
            "no private lease is left: {name}"
        );
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert!(file.try_lock().is_err(), "{name} is held by its live root");
        published += 1;
    }
    assert_eq!(published, 1);
    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_each_worker_is_priced_by_its_daemon_bound_model_not_the_reply() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::start(dir.path(), 0x2951);
    let bindings = ModelBindings::parse(concat!(
        "[[grant]]\nattested_image = \"img-a\"\nsigning_key_id = \"key\"\n[grant.egress_models]\nanthropic = \"bound-model-a\"\n",
        "[[grant]]\nattested_image = \"img-b\"\nsigning_key_id = \"key\"\n[grant.egress_models]\nanthropic = \"bound-model-b\"\n",
        "[[grant]]\nattested_image = \"img-c\"\nsigning_key_id = \"key\"\n[grant.egress_models]\nanthropic = \"bound-model-unpriced\"\n",
        "[[grant]]\nattested_image = \"img-d\"\nsigning_key_id = \"key\"\n[grant.egress_models]\nopenai = \"bound-model-a\"\n",
    ))
    .unwrap();
    let pricing = pricing_file(
        dir.path(),
        &[
            ("anthropic", "bound-model-a", 2, 3),
            ("anthropic", "bound-model-b", 7, 11),
            // The model the reply and the Worker claim: priced highest, must never be selected.
            ("anthropic", REPLY_MODEL, 900, 900),
            ("anthropic", REQUEST_MODEL, 800, 800),
        ],
    );
    // (pid, grant image, reply usage), identical known counts for the two priced Workers.
    let workers = [
        (61u32, "img-a", (1000u32, 1000u32)),
        (62, "img-b", (1000, 1000)),
        (63, "img-c", (1000, 1000)),
        (64, "img-d", (1000, 1000)),
        (65, "img-none", (1000, 1000)),
        (66, "img-a", (0, 0)),
    ];
    let mut peers = Vec::new();
    for (pid, image, (input, output)) in workers {
        let peer = Peer::start(Some(chat(REPLY_MODEL, input, output)), None, false);
        let mut lease = world.lease(
            pid,
            &peer.authority,
            ProviderKind::Anthropic,
            bindings.resolve(image, "key"),
        );
        post(
            &lease,
            &peer.authority,
            "/v1/chat/completions",
            &request_body(),
        );
        lease.finish(true).unwrap();
        peers.push(peer);
    }
    // An unreadable reply of a bound Worker stays unknown, whatever the price.
    let broken = Peer::start(Some("not json".into()), None, false);
    let mut lease = world.lease(
        67,
        &broken.authority,
        ProviderKind::Anthropic,
        bindings.resolve("img-a", "key"),
    );
    post(
        &lease,
        &broken.authority,
        "/v1/chat/completions",
        &request_body(),
    );
    lease.finish(true).unwrap();

    let report = world.report(&this_month(), &pricing);
    let cost = |pid| row(&report, pid)["cost_micro"].as_u64().unwrap();
    assert_eq!(
        (cost(61), cost(62)),
        (5, 18),
        "the bound model's own rate, per Worker: {report}"
    );
    assert_eq!(
        report["total_cost_micro"], 23,
        "the claimed models contribute nothing"
    );
    for pid in [61, 62] {
        let r = row(&report, pid);
        assert_eq!(
            (r["tokens_in"].clone(), r["tokens_out"].clone()),
            (1000.into(), 1000.into())
        );
        assert_eq!(r["unpriced"], 0);
    }
    assert_eq!(row(&report, 61)["model"], "bound-model-a");
    assert_eq!(row(&report, 62)["model"], "bound-model-b");
    // Bound model without a rate; a binding for another provider; no binding: explicitly unpriced.
    for pid in [63, 64, 65] {
        let r = row(&report, pid);
        assert_eq!(
            (r["cost_micro"].clone(), r["unpriced"].clone()),
            (0.into(), 1.into()),
            "pid {pid}"
        );
    }
    assert_eq!(row(&report, 63)["model"], "bound-model-unpriced");
    assert_eq!(
        row(&report, 64)["model"],
        "unavailable",
        "a binding for another provider is unused"
    );
    assert_eq!(row(&report, 65)["model"], "unavailable");
    // A known zero is known, priced at zero, not unpriced and not unknown.
    let zero = row(&report, 66);
    assert_eq!(
        (
            zero["cost_micro"].clone(),
            zero["unpriced"].clone(),
            zero["usage_unknown"].clone()
        ),
        (0.into(), 0.into(), 0.into())
    );
    // Unreadable usage: unknown, no dimensions, no cost, even with a priced binding.
    let unknown = row(&report, 67);
    assert_eq!(
        (
            unknown["usage_unknown"].clone(),
            unknown["tokens_in"].clone(),
            unknown["cost_micro"].clone()
        ),
        (1.into(), 0.into(), 0.into())
    );
    // The reply's and the Worker's claimed models are persisted nowhere.
    let text = world.all_text();
    assert!(!text.contains(REPLY_MODEL) && !text.contains(REQUEST_MODEL));
    world.stop().await;
}

// ── AC4: one accounting effect ───────────────────────────────────────────────────────────────

struct Mono;
impl HoldClock for Mono {
    fn mono_ns(&self) -> u64 {
        1
    }
    fn wall_ns(&self) -> u64 {
        1_700_000_000_000_000_000
    }
}

struct Local(AtomicU64);
impl Provider for Local {
    fn complete(&self, _: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(InferenceResponse {
            text: "ok".into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1000,
                output_tokens: 1000,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "local".into(),
                endpoint_url: "http://localhost".into(),
                model_id: Some("m".into()),
            },
        })
    }
}

fn ledger(db: &Path) -> Vec<(String, String, i64, i64, i64, Option<i64>, String)> {
    let conn = rusqlite::Connection::open(db).unwrap();
    let mut statement = conn
        .prepare(
            "SELECT attempt_id, subject, pid, boot_id, reserved_num, settled_num, state \
             FROM budget_attempt ORDER BY attempt_id",
        )
        .unwrap();
    let rows = statement
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    rows
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn budget_worker_metering_and_recovery_never_move_the_24_6_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_of(dir.path());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let log = Arc::new(TransparencyLogAdapter::open(&db, 0x2961).unwrap());
    // The real controller and guarded driver over the durable ledger.
    let policy = Arc::new(
        BudgetPolicy::parse(
            &serde_json::json!({
                "version": 1, "delta_ms": 1_000_000, "max_admissions": 10, "max_outstanding": 10,
                "max_attempt_micro_usd": 1_000_000_000u64,
                "prices": [{"provider":"local","model":"m","in_micro_per_1k":2,
                            "out_micro_per_1k":3,"max_input_tokens":1000,"default":true}],
                "budgets": [{"spirit": "ops-spirit", "limit_micro_usd": 1_000_000}],
            })
            .to_string(),
        )
        .unwrap(),
    );
    let control = BudgetControl::open(
        policy,
        Arc::clone(&log),
        Arc::new(Mono),
        0x2961,
        Arc::new(PolicyTable::new()),
        Arc::new(DenyPublisher::default()),
    )
    .unwrap();
    control.set_resolver(Resolver {
        instance_of: Box::new(|pid| (pid == 77).then(|| ("ops-spirit".to_owned(), 1))),
        pid_of: Box::new(|_| Some(77)),
    });
    control.tick().unwrap();
    let local = Arc::new(Local(AtomicU64::new(0)));
    let mut drivers: BTreeMap<String, Arc<dyn Provider>> =
        BTreeMap::from([("local".to_owned(), Arc::clone(&local) as Arc<dyn Provider>)]);
    guard_providers(&mut drivers, &control);
    let token = CapabilityToken::new(TokenId([7; 16]), 77, u64::MAX, [0; 64]);
    let request = || {
        let mut options = InferenceOptions::default();
        options.max_tokens = 1000;
        InferenceRequest::new(
            77,
            token.clone(),
            "hello".into(),
            options,
            Some("local".into()),
            Vec::new(),
        )
    };
    // One real guarded attempt settles with its actual; one is reserved and then lost (crash-held).
    drivers["local"].complete(&request()).unwrap();
    let held = control
        .admit("local", &request())
        .unwrap()
        .expect("reserved");
    let driver_ledger = ledger(&db);
    assert_eq!(driver_ledger.len(), 2);
    assert_eq!(
        local.0.load(Ordering::SeqCst),
        1,
        "the driver was called once"
    );
    let states: Vec<_> = driver_ledger.iter().map(|row| row.6.as_str()).collect();
    assert!(
        states.contains(&"settled") && states.contains(&"reserved"),
        "{states:?}"
    );
    assert!(driver_ledger
        .iter()
        .all(|row| row.1 == "ops-spirit" && row.2 == 77));

    // A Worker attempt completes, and another is orphaned by a killed daemon and recovered.
    let world = World::start(dir.path(), 0x2962);
    let done = Peer::start(Some(chat("m", 10, 20)), None, false);
    let mut lease = world.lease(
        78,
        &done.authority,
        ProviderKind::Anthropic,
        vec![(ProviderKind::Anthropic, "bound-model-a".into())],
    );
    post(
        &lease,
        &done.authority,
        "/v1/chat/completions",
        &request_body(),
    );
    lease.finish(true).unwrap();
    world.stop().await;
    let lost = Peer::start(None, None, false);
    kill_without_unwinding(crash_daemon(dir.path(), &lost, 1, "bound-model-a"));
    let recovered = World::start(dir.path(), 0x2963);
    assert_eq!(
        recovered.costs().len(),
        2,
        "one known and one unknown Worker frame"
    );
    let pricing = pricing_file(dir.path(), &[("anthropic", "bound-model-a", 2, 3)]);
    let first = recovered.report(&this_month(), &pricing);
    let second = recovered.report(&this_month(), &pricing);
    assert_eq!(first, second, "reading is stable and changes nothing");

    // The driver alone owns the ledger: the identical attempts, states and weighted spend.
    assert_eq!(
        ledger(&db),
        driver_ledger,
        "no egress, recovery or report effect on the budget"
    );
    assert_eq!(local.0.load(Ordering::SeqCst), 1);
    drop(held);
    recovered.stop().await;
}
