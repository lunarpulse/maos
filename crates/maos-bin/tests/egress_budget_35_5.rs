#![cfg(all(unix, feature = "network"))]
#![forbid(unsafe_code)]

//! Story 35.5 (AD-20, OKR-1 hole 3) — a budgeted CLI Worker's provider spend is held to its budget
//! at the egress proxy, witnessed through the production wiring in process: the real
//! `EgressHandle`, per-Worker proxies, `WorkerMeter` bound to a budget subject, the real
//! `BudgetControl` over a durable ledger (ticked by the test), and counting loopback providers. No
//! Worker CLI, paid provider or substrate is needed.
//!
//! Plants (NOT applied here; the orchestrator runs the real-tree plant): `budget_control.rs`,
//! `admit_locked`: drop the `budget_halted` refusal for the egress path. Red:
//! `after_a_breach_a_worker_call_is_refused_503_with_no_upstream_byte`.
//! `egress_usage.rs`, `WorkerMeter::begin_budgeted`: skip `judge`. Red:
//! `a_request_the_meter_cannot_price_is_refused_before_any_connection_or_row`.
//! `Ticket::drop`: never release. Red: `a_failed_pending_write_releases_the_reservation_*`.

use maos_bin::{
    budget_control::{BudgetControl, Resolver},
    budget_deny::DenyPublisher,
    budget_policy::BudgetPolicy,
    egress::{worker_outbound_over, EgressHandle, WorkerEgress},
    egress_usage::ProviderKind,
};
use maos_domain::{
    approval_hold::HoldClock,
    cost::{CostDimension, UsageFrame, UsageUnknownReason},
    invariants::i1::{CapabilityToken, TokenId},
    ports::inference::{InferenceOptions, InferenceRequest},
};
use maos_egress::Credential;
use maos_kernel_core::{
    capability::cap_policy::PolicyTable,
    iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter},
};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::TcpListener,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const WALL_BASE_NS: u64 = 1_700_000_000_000_000_000; // 2023-11
const MONTH_NS: u64 = 31 * 86_400 * 1_000_000_000;
const ROUTER_PID: u32 = 77;
const VENDOR_KEY: &str = "SYNTHETIC-VENDOR-KEY";
/// Provider prices of the rig: micro-USD per 1,000 tokens.
const IN: u128 = 2;
const OUT: u128 = 3;
const MAX_INPUT: u128 = 10_000;
const MODEL: &str = "claude-x";
const OPENAI_MODEL: &str = "gpt-x";

#[derive(Default)]
struct Clock {
    mono: AtomicU64,
    wall: AtomicU64,
}

impl HoldClock for Clock {
    fn mono_ns(&self) -> u64 {
        self.mono.load(Ordering::SeqCst)
    }
    fn wall_ns(&self) -> u64 {
        WALL_BASE_NS + self.wall.load(Ordering::SeqCst)
    }
}

#[derive(Clone)]
struct Cfg {
    /// The limit of every budgeted class name, micro-USD.
    limit: u64,
    admissions: u32,
    outstanding: u32,
    /// `max_attempt_micro_usd`.
    attempt: u64,
    /// The price rows' `max_output_tokens`.
    pin: Option<u64>,
    tick: bool,
}

impl Default for Cfg {
    fn default() -> Self {
        Self {
            limit: 1_000_000,
            admissions: 1_000,
            outstanding: 1_000,
            attempt: 1_000_000,
            pin: None,
            tick: true,
        }
    }
}

fn policy_json(cfg: &Cfg) -> String {
    let row = |provider: &str, model: &str| {
        let mut row = serde_json::json!({
            "provider": provider, "model": model, "in_micro_per_1k": IN as u64,
            "out_micro_per_1k": OUT as u64, "max_input_tokens": MAX_INPUT as u64, "default": true,
        });
        if let Some(pin) = cfg.pin {
            row["max_output_tokens"] = pin.into();
        }
        row
    };
    serde_json::json!({
        "version": 1, "delta_ms": 1_000_000, "max_admissions": cfg.admissions,
        "max_outstanding": cfg.outstanding, "max_attempt_micro_usd": cfg.attempt,
        "prices": [row("anthropic", MODEL), row("openai", OPENAI_MODEL), row("local", "m")],
        "budgets": [
            {"spirit": "reviewer-cli", "limit_micro_usd": cfg.limit},
            {"spirit": "auditor-cli", "limit_micro_usd": cfg.limit},
            {"spirit": "zero-cli", "limit_micro_usd": 0},
            {"spirit": "ops-spirit", "limit_micro_usd": cfg.limit},
        ],
    })
    .to_string()
}

/// One scripted upstream answer.
struct Script {
    status: &'static str,
    body: String,
    /// Bytes promised in `Content-Length` but never sent (a reply cut short).
    shortfall: usize,
    /// Parked until released, after the request was read.
    hold: Option<mpsc::Receiver<()>>,
    delay: Duration,
    /// Close the connection without answering.
    reset: bool,
}

impl Script {
    fn ok(body: impl Into<String>) -> Self {
        Self {
            status: "200 OK",
            body: body.into(),
            shortfall: 0,
            hold: None,
            delay: Duration::ZERO,
            reset: false,
        }
    }
}

fn messages_reply(input: u64, output: u64) -> String {
    format!("{{\"type\":\"message\",\"usage\":{{\"input_tokens\":{input},\"output_tokens\":{output}}}}}")
}

#[derive(Default)]
struct UpState {
    accepts: AtomicUsize,
    bodies: Mutex<Vec<Vec<u8>>>,
    scripts: Mutex<VecDeque<Script>>,
    default_body: Mutex<String>,
    on_request: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// A loopback provider that never blocks on `accept`: it counts connections, records every request
/// body and answers from a script queue (a default JSON usage reply when the queue is empty).
struct Upstream {
    authority: String,
    state: Arc<UpState>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Upstream {
    fn start(default_body: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let state = Arc::new(UpState::default());
        *state.default_body.lock() = default_body.to_owned();
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, halt) = (Arc::clone(&state), Arc::clone(&stop));
        let thread = thread::spawn(move || {
            while !halt.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        shared.accepts.fetch_add(1, Ordering::SeqCst);
                        let shared = Arc::clone(&shared);
                        thread::spawn(move || serve(socket, &shared));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            authority,
            state,
            stop,
            thread: Some(thread),
        }
    }

    fn accepts(&self) -> usize {
        self.state.accepts.load(Ordering::SeqCst)
    }

    fn bodies(&self) -> Vec<Vec<u8>> {
        self.state.bodies.lock().clone()
    }

    fn script(&self, script: Script) {
        self.state.scripts.lock().push_back(script);
    }
}

impl Drop for Upstream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(mut socket: std::net::TcpStream, state: &UpState) {
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if socket.read_exact(&mut byte).is_err() {
            return;
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head).to_ascii_lowercase();
    assert!(
        text.contains(&format!("bearer {}", VENDOR_KEY.to_ascii_lowercase())),
        "daemon credential injected"
    );
    let length: usize = text
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |value| value.trim().parse().unwrap());
    let mut body = vec![0; length];
    if socket.read_exact(&mut body).is_err() {
        return;
    }
    state.bodies.lock().push(body);
    if let Some(hook) = &*state.on_request.lock() {
        hook();
    }
    let script = state
        .scripts
        .lock()
        .pop_front()
        .unwrap_or_else(|| Script::ok(state.default_body.lock().clone()));
    if let Some(hold) = script.hold {
        let _ = hold.recv();
    }
    thread::sleep(script.delay);
    if script.reset {
        return;
    }
    let total = script.body.len() + script.shortfall;
    let _ = write!(
        socket,
        "HTTP/1.1 {}\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n",
        script.status
    );
    let _ = socket.write_all(script.body.as_bytes());
    let _ = socket.flush();
}

struct World {
    _home: tempfile::TempDir,
    db: PathBuf,
    log: Arc<TransparencyLogAdapter>,
    clock: Arc<Clock>,
    control: Arc<BudgetControl>,
    handle: EgressHandle,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
    anthropic: Upstream,
    openai: Upstream,
}

impl World {
    async fn start(cfg: Cfg) -> Self {
        let home = tempfile::tempdir().unwrap();
        let db = home.path().join("xdg/maos/audit/transparency.sqlite");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let log = Arc::new(TransparencyLogAdapter::open(&db, 0x3555).unwrap());
        let clock = Arc::new(Clock::default());
        let control = BudgetControl::open(
            Arc::new(BudgetPolicy::parse(&policy_json(&cfg)).unwrap()),
            Arc::clone(&log),
            Arc::clone(&clock) as Arc<dyn HoldClock>,
            0x3555,
            Arc::new(PolicyTable::new()),
            Arc::new(DenyPublisher::default()),
        )
        .unwrap();
        control.set_resolver(Resolver {
            instance_of: Box::new(|pid| (pid == ROUTER_PID).then(|| ("ops-spirit".to_owned(), 1))),
            pid_of: Box::new(|_| Some(ROUTER_PID)),
        });
        if cfg.tick {
            control.tick().unwrap();
        }
        let cancel = CancellationToken::new();
        let (handle, task) = EgressHandle::start(
            home.path().join("run"),
            Arc::clone(&log),
            cancel.clone(),
            worker_outbound_over(
                maos_domain::outbound::OutboundPolicy::strict().allow_loopback_http(),
                &maos_domain::outbound_declaration::Declarations::default(),
            ),
        )
        .unwrap();
        handle.bind_budget(Arc::clone(&control));
        let anthropic = Upstream::start(&messages_reply(1_000, 500));
        let openai =
            Upstream::start("{\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":500}}");
        handle.bind_provider(
            anthropic.authority.clone().try_into().unwrap(),
            ProviderKind::Anthropic,
        );
        handle.bind_provider(
            openai.authority.clone().try_into().unwrap(),
            ProviderKind::OpenAi,
        );
        Self {
            _home: home,
            db,
            log,
            clock,
            control,
            handle,
            cancel,
            task,
            anthropic,
            openai,
        }
    }

    async fn stop(self) {
        self.cancel.cancel();
        self.task.await.unwrap().unwrap();
    }

    /// A Worker bound to `subject` (`None`: unbudgeted) whose grant binds `MODEL` and
    /// `OPENAI_MODEL`.
    fn worker(&self, pid: u32, subject: Option<&str>) -> Worker {
        self.worker_with(
            pid,
            subject,
            vec![
                (ProviderKind::Anthropic, MODEL.to_owned()),
                (ProviderKind::OpenAi, OPENAI_MODEL.to_owned()),
            ],
            &[],
        )
    }

    fn worker_with(
        &self,
        pid: u32,
        subject: Option<&str>,
        models: Vec<(ProviderKind, String)>,
        extra: &[&str],
    ) -> Worker {
        let mut granted: Vec<maos_domain::host_grant::EgressDestination> = vec![
            self.anthropic.authority.clone().try_into().unwrap(),
            self.openai.authority.clone().try_into().unwrap(),
        ];
        granted.extend(extra.iter().map(|a| (*a).to_owned().try_into().unwrap()));
        let lease = self
            .handle
            .spawn(
                pid,
                &format!("worker-{pid}"),
                &granted,
                &granted,
                Credential::Bearer(VENDOR_KEY.into()),
                Duration::from_secs(60),
                Some(format!("topology:{pid}")),
                models,
                subject.map(str::to_owned),
            )
            .unwrap();
        Worker { pid, lease }
    }

    fn sql(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(&self.db).unwrap()
    }

    fn count(&self, table: &str) -> i64 {
        self.sql()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    /// `(attempt_id, subject, pid, reserved_num, settled_num, state)` of every attempt, by id.
    fn rows(&self) -> Vec<Row> {
        read_rows(&self.sql())
    }

    fn cost_frames(&self) -> Vec<UsageFrame> {
        self.log
            .query_frames(FrameFilter {
                kind: Some(FrameKind::CostAttribution),
                ..Default::default()
            })
            .unwrap()
            .iter()
            .map(|row| serde_json::from_slice(&row.payload_redacted).unwrap())
            .collect()
    }

    /// The confirmed refusal rows `(intent, reason)` of one Worker pid, oldest first.
    fn blocks(&self, pid: u32) -> Vec<(String, String)> {
        self.log
            .query_frames(FrameFilter {
                spirit_pid: Some(pid),
                kind: Some(FrameKind::SandboxBlock),
                ..Default::default()
            })
            .unwrap()
            .iter()
            .map(|row| {
                let payload: serde_json::Value =
                    serde_json::from_slice(&row.payload_redacted).unwrap();
                (
                    row.intent.clone(),
                    payload["reason"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }
}

type Row = (String, String, i64, i64, Option<i64>, String);

fn read_rows(conn: &rusqlite::Connection) -> Vec<Row> {
    let mut statement = conn
        .prepare(
            "SELECT attempt_id, subject, pid, reserved_num, settled_num, state \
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
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    rows
}

struct Worker {
    pid: u32,
    lease: WorkerEgress,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.lease.finish(true);
    }
}

#[derive(Debug)]
struct Answer {
    status: u16,
    body: String,
}

fn raw_post(
    socket_path: &Path,
    bearer: &str,
    authority: &str,
    route: &str,
    headers: &str,
    body: &[u8],
) -> Answer {
    let mut socket = UnixStream::connect(socket_path).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        socket,
        "POST /{authority}{route} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {bearer}\r\n{headers}Content-Length: {}\r\n\r\n",
        body.len()
    )
    .unwrap();
    socket.write_all(body).unwrap();
    let mut out = Vec::new();
    let _ = socket.read_to_end(&mut out);
    let text = String::from_utf8_lossy(&out).into_owned();
    let status = text
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = text
        .split_once("\r\n\r\n")
        .map_or_else(String::new, |(_, body)| body.to_owned());
    Answer { status, body }
}

impl Worker {
    fn post(&self, upstream: &Upstream, route: &str, body: &[u8]) -> Answer {
        self.post_with(upstream, route, "", body)
    }

    fn post_with(&self, upstream: &Upstream, route: &str, headers: &str, body: &[u8]) -> Answer {
        raw_post(
            self.lease.socket_path(),
            self.lease.bearer(),
            &upstream.authority,
            route,
            headers,
            body,
        )
    }
}

fn messages_body(max_tokens: u64) -> Vec<u8> {
    format!("{{\"model\":\"{MODEL}\",\"max_tokens\":{max_tokens},\"messages\":[]}}").into_bytes()
}

fn num(tokens_in: u128, tokens_out: u128) -> i64 {
    (tokens_in * IN + tokens_out * OUT) as i64
}

fn router_request() -> InferenceRequest {
    let token = CapabilityToken::new(TokenId([7; 16]), ROUTER_PID, u64::MAX, [0; 64]);
    let mut options = InferenceOptions::default();
    options.max_tokens = 100;
    InferenceRequest::new(
        ROUTER_PID,
        token,
        "hello".into(),
        options,
        Some("local".into()),
        Vec::new(),
    )
}

/// Every byte of the ledger file (and its WAL) a canary could hide in.
fn database_bytes(db: &Path) -> Vec<u8> {
    let mut bytes = std::fs::read(db).unwrap();
    let mut wal = db.as_os_str().to_owned();
    wal.push("-wal");
    if let Ok(more) = std::fs::read(wal) {
        bytes.extend(more);
    }
    bytes
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

macro_rules! world_test {
    ($name:ident, $cfg:expr, |$world:ident| $body:block) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            let $world = World::start($cfg).await;
            $body
            $world.stop().await;
        }
    };
}

// -- AC14 / AC15: the hole 3 witness --------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_breach_a_worker_call_is_refused_503_with_no_upstream_byte() {
    let world = World::start(Cfg {
        // 10 micro-USD = 10,000 numerator units; one observed 10,000-token input settles at 20,000.
        limit: 10,
        ..Cfg::default()
    })
    .await;
    let worker = world.worker(41, Some("reviewer-cli"));
    *world.anthropic.state.default_body.lock() = messages_reply(10_000, 0);
    let first = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
    assert_eq!(first.status, 200, "{first:?}");
    assert_eq!(world.anthropic.accepts(), 1);
    world.control.tick().unwrap();
    assert_eq!(
        world.control.pending().unwrap().len(),
        1,
        "one pending halt"
    );

    let second = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
    assert_eq!(second.status, 503);
    assert_eq!(second.body, "budget_halted");
    // No upstream connection was opened and no request byte was written.
    assert_eq!(
        world.anthropic.accepts(),
        1,
        "no second upstream connection"
    );
    assert_eq!(world.anthropic.bodies().len(), 1, "no second request body");
    // The refusal row was confirmed before the 503 was answered: it is already readable.
    assert_eq!(
        world.blocks(41),
        [(
            format!("sandbox.block.egress.{}", world.anthropic.authority),
            "budget_halted".to_owned()
        )]
    );
    assert_eq!(
        world.rows().len(),
        1,
        "no attempt was reserved after the halt"
    );
    world.stop().await;
}

// -- AC16, AC17 (priced half), AC12, AC20, AC21 ---------------------------------------------------

world_test!(
    an_admitted_call_reserves_then_journals_then_sends_and_settles_at_observed_usage,
    Cfg::default(),
    |world| {
        // The pending row may only be inserted after the reservation exists.
        world
            .sql()
            .execute_batch(
                "CREATE TRIGGER order_guard BEFORE INSERT ON egress_attempt_pending \
                 WHEN NOT EXISTS (SELECT 1 FROM budget_attempt \
                     WHERE attempt_id = NEW.attempt_id AND state = 'reserved') \
                 BEGIN SELECT RAISE(ABORT, 'order'); END;",
            )
            .unwrap();
        // What the provider can see of the ledger at the moment the request reaches it.
        let at_provider: Arc<Mutex<Option<(Vec<Row>, i64)>>> = Arc::default();
        {
            let (db, seen) = (world.db.clone(), Arc::clone(&at_provider));
            *world.anthropic.state.on_request.lock() = Some(Box::new(move || {
                let conn = rusqlite::Connection::open(&db).unwrap();
                let pending = conn
                    .query_row("SELECT COUNT(*) FROM egress_attempt_pending", [], |r| {
                        r.get(0)
                    })
                    .unwrap();
                *seen.lock() = Some((read_rows(&conn), pending));
            }));
        }
        let worker = world.worker(42, Some("reviewer-cli"));
        let body = messages_body(100);
        let answer = worker.post(&world.anthropic, "/v1/messages", &body);
        assert_eq!(answer.status, 200, "{answer:?}");

        // AC12: the provider received the Worker's body byte for byte.
        assert_eq!(world.anthropic.bodies(), [body]);
        // AC16: when the first byte arrived, the reservation and the pending row both existed.
        let (rows, pending) = at_provider.lock().take().unwrap();
        assert_eq!(pending, 1);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].5, "reserved",
            "still reserved when the byte arrived"
        );
        assert!(rows[0].0.starts_with("e29-"));
        // After the reply: settled at the observed usage priced by the row (AC20).
        let rows = world.rows();
        assert_eq!(rows.len(), 1);
        let (id, subject, pid, reserved, settled, state) = rows[0].clone();
        assert_eq!(subject, "reviewer-cli");
        assert_eq!(pid, 42);
        assert_eq!(reserved, num(MAX_INPUT, 100));
        assert_eq!(settled, Some(num(1_000, 500)));
        assert_eq!(state, "settled");
        assert_eq!(world.count("egress_attempt_pending"), 0);
        // AC21: one cost frame, under the same id.
        let frames = world.cost_frames();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].attempt.as_deref(), Some(id.as_str()));
        assert_eq!(frames[0].usage_unknown, None);
        // The request's own text is in no row.
        assert!(!contains(&database_bytes(&world.db), "\"messages\""));
    }
);

world_test!(
    a_native_router_call_yields_one_attempt_row_and_no_egress_cost_frame,
    Cfg::default(),
    |world| {
        let before = world.cost_frames().len();
        let attempt = world
            .control
            .admit("local", &router_request())
            .unwrap()
            .unwrap();
        let rows = world.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, "ops-spirit");
        assert_eq!(world.cost_frames().len(), before, "no egress cost frame");
        drop(attempt);
    }
);

world_test!(
    a_request_with_no_cap_is_reserved_at_the_pinned_ceiling_and_forwarded_unchanged,
    Cfg {
        pin: Some(4_096),
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(43, Some("reviewer-cli"));
        let body = format!("{{\"model\":\"{MODEL}\",\"messages\":[]}}").into_bytes();
        let answer = worker.post(&world.anthropic, "/v1/messages", &body);
        assert_eq!(answer.status, 200, "{answer:?}");
        assert_eq!(world.anthropic.bodies(), [body], "never rewritten");
        let rows = world.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].3, num(MAX_INPUT, 4_096));
        assert_eq!(
            rows[0].4,
            Some(num(1_000, 500)),
            "settled at observed usage"
        );
        assert_eq!(rows[0].5, "settled");
    }
);

world_test!(
    each_route_reads_its_own_cap_and_a_passing_request_is_forwarded_unchanged,
    Cfg::default(),
    |world| {
        let worker = world.worker(44, Some("reviewer-cli"));
        let chat = |extra: &str| {
            format!("{{\"model\":\"{OPENAI_MODEL}\",{extra}\"messages\":[]}}").into_bytes()
        };
        let cases: Vec<(&Upstream, &str, Vec<u8>, u128)> = vec![
            (&world.anthropic, "/v1/messages", messages_body(111), 111),
            (
                &world.openai,
                "/v1/chat/completions",
                chat("\"max_tokens\":222,"),
                222,
            ),
            (
                &world.openai,
                "/v1/chat/completions",
                chat("\"max_completion_tokens\":333,"),
                333,
            ),
            // Both chat caps present reserve at the larger.
            (
                &world.openai,
                "/v1/chat/completions",
                chat("\"max_tokens\":50,\"max_completion_tokens\":444,"),
                444,
            ),
            (
                &world.openai,
                "/v1/responses",
                format!("{{\"model\":\"{OPENAI_MODEL}\",\"max_output_tokens\":555}}").into_bytes(),
                555,
            ),
        ];
        for (upstream, route, body, _) in &cases {
            let answer = worker.post(upstream, route, body);
            assert_eq!(answer.status, 200, "{route}: {answer:?}");
            assert!(
                upstream.bodies().contains(body),
                "{route}: the body reached the provider unchanged"
            );
        }
        let mut reserved: Vec<i64> = world.rows().iter().map(|row| row.3).collect();
        reserved.sort_unstable();
        let mut expected: Vec<i64> = cases.iter().map(|case| num(MAX_INPUT, case.3)).collect();
        expected.sort_unstable();
        assert_eq!(reserved, expected, "each reserved at its route's own cap");
    }
);

// -- AC4 to AC11: refused before forwarding -------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_the_meter_cannot_price_is_refused_before_any_connection_or_row() {
    let world = World::start(Cfg::default()).await;
    let worker = world.worker(45, Some("reviewer-cli"));
    let unbound = world.worker_with(46, Some("reviewer-cli"), Vec::new(), &[]);
    let unpriced = world.worker_with(
        47,
        Some("reviewer-cli"),
        vec![(ProviderKind::Anthropic, "claude-no-price-row".to_owned())],
        &[],
    );
    let canary = "CANARY-MODEL-TEXT";
    let pad = "x".repeat(10_001);
    let chat = |extra: &str| {
        format!("{{\"model\":\"{OPENAI_MODEL}\",{extra}\"messages\":[]}}").into_bytes()
    };
    let anthropic = &world.anthropic;
    let openai = &world.openai;
    let cases: Vec<(&str, &Worker, &Upstream, &str, &str, Vec<u8>, &str)> = vec![
        // AC4: a route outside the provider's inference routes.
        (
            "route",
            &worker,
            anthropic,
            "/v1/complete",
            "",
            messages_body(10),
            "budget_route_unpriced",
        ),
        (
            "route",
            &worker,
            openai,
            "/v1/embeddings",
            "",
            chat("\"max_tokens\":1,"),
            "budget_route_unpriced",
        ),
        // AC5: a model other than the bound one, an absent one, a non-string one, none bound.
        (
            "model",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            format!("{{\"model\":\"{canary}\",\"max_tokens\":10}}").into_bytes(),
            "budget_model_unbound",
        ),
        (
            "model",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            b"{\"max_tokens\":10}".to_vec(),
            "budget_model_unbound",
        ),
        (
            "model",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            b"{\"model\":7,\"max_tokens\":10}".to_vec(),
            "budget_model_unbound",
        ),
        (
            "model",
            &unbound,
            anthropic,
            "/v1/messages",
            "",
            messages_body(10),
            "budget_model_unbound",
        ),
        // AC6: a bound model with no price row.
        (
            "price",
            &unpriced,
            anthropic,
            "/v1/messages",
            "",
            b"{\"model\":\"claude-no-price-row\",\"max_tokens\":10}".to_vec(),
            "budget_unpriced",
        ),
        // AC7: a body longer than `max_input_tokens` bytes.
        (
            "size",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            format!("{{\"model\":\"{MODEL}\",\"max_tokens\":10,\"pad\":\"{pad}\"}}").into_bytes(),
            "budget_liability",
        ),
        // AC8: no cap and no pinned ceiling, on each route.
        (
            "cap",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            format!("{{\"model\":\"{MODEL}\"}}").into_bytes(),
            "budget_liability",
        ),
        (
            "cap",
            &worker,
            openai,
            "/v1/chat/completions",
            "",
            chat(""),
            "budget_liability",
        ),
        (
            "cap",
            &worker,
            openai,
            "/v1/responses",
            "",
            format!("{{\"model\":\"{OPENAI_MODEL}\"}}").into_bytes(),
            "budget_liability",
        ),
        // AC9: several completions.
        (
            "n",
            &worker,
            openai,
            "/v1/chat/completions",
            "",
            chat("\"max_tokens\":5,\"n\":2,"),
            "budget_liability",
        ),
        // AC11: bodies the meter cannot judge.
        (
            "encoded",
            &worker,
            anthropic,
            "/v1/messages",
            "Content-Encoding: gzip\r\n",
            messages_body(10),
            "budget_liability",
        ),
        (
            "array",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            b"[1,2]".to_vec(),
            "budget_liability",
        ),
        (
            "text",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            b"not json".to_vec(),
            "budget_liability",
        ),
        (
            "repeated",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            format!("{{\"model\":\"{MODEL}\",\"max_tokens\":10,\"max_tokens\":99999}}")
                .into_bytes(),
            "budget_liability",
        ),
        (
            "variant",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            format!("{{\"model\":\"{MODEL}\",\"max_tokens\":10,\"Max_Tokens\":99999}}")
                .into_bytes(),
            "budget_liability",
        ),
        (
            "string cap",
            &worker,
            anthropic,
            "/v1/messages",
            "",
            format!("{{\"model\":\"{MODEL}\",\"max_tokens\":\"10\"}}").into_bytes(),
            "budget_liability",
        ),
    ];
    for (name, worker, upstream, route, headers, body, code) in &cases {
        let answer = worker.post_with(upstream, route, headers, body);
        assert_eq!(answer.status, 503, "{name}: {answer:?}");
        assert_eq!(&answer.body, code, "{name}");
    }
    assert_eq!(world.anthropic.accepts() + world.openai.accepts(), 0);
    assert_eq!(world.count("budget_attempt"), 0);
    assert_eq!(world.count("egress_attempt_pending"), 0);
    assert!(world.cost_frames().is_empty());
    // The refusal rows carry the code as the reason and never the request's model text.
    let reasons: Vec<String> = world.blocks(45).into_iter().map(|row| row.1).collect();
    assert_eq!(
        reasons.len(),
        cases.iter().filter(|case| case.1.pid == 45).count(),
        "one row per refused call of this Worker"
    );
    assert!(reasons.iter().all(|reason| reason.starts_with("budget_")));
    assert!(!contains(&database_bytes(&world.db), canary));
    assert!(!contains(
        &database_bytes(&world.db),
        "claude-no-price-row\""
    ));
    world.stop().await;
}

world_test!(
    a_liability_above_the_attempt_cap_is_refused,
    Cfg {
        // 10 micro-USD = 10,000 numerator units, below `price(max_input_tokens, 100)` = 20,300.
        attempt: 10,
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(48, Some("reviewer-cli"));
        let answer = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(
            (answer.status, answer.body.as_str()),
            (503, "budget_liability")
        );
        assert_eq!(world.anthropic.accepts(), 0);
        assert_eq!(world.count("budget_attempt"), 0);
    }
);

world_test!(
    anthropic_token_counting_is_forwarded_with_no_reservation_and_no_row,
    Cfg::default(),
    |world| {
        let worker = world.worker(49, Some("reviewer-cli"));
        let body = format!("{{\"model\":\"{MODEL}\",\"messages\":[]}}").into_bytes();
        let answer = worker.post(&world.anthropic, "/v1/messages/count_tokens", &body);
        assert_eq!(answer.status, 200, "{answer:?}");
        assert_eq!(world.anthropic.bodies(), [body]);
        assert_eq!(world.count("budget_attempt"), 0);
        assert_eq!(world.count("egress_attempt_pending"), 0);
        assert!(world.cost_frames().is_empty());
    }
);

// -- AC13 -------------------------------------------------------------------------------------------

world_test!(
    a_zero_budget_refuses_budget_zero_and_writes_no_row_of_any_kind,
    Cfg::default(),
    |world| {
        let worker = world.worker(50, Some("zero-cli"));
        let answer = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!((answer.status, answer.body.as_str()), (503, "budget_zero"));
        assert_eq!(world.anthropic.accepts(), 0);
        assert_eq!(world.count("budget_attempt"), 0);
        assert_eq!(world.count("egress_attempt_pending"), 0);
        let limits: i64 = world
            .sql()
            .query_row(
                "SELECT COUNT(*) FROM budget_limit WHERE subject = 'zero-cli'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(limits, 0, "a zero subject has no limit row");
    }
);

// -- AC15: the router's admission rules, through the proxy ----------------------------------------

world_test!(
    an_epoch_closed_before_the_first_tick_refuses_a_worker,
    Cfg {
        tick: false,
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(51, Some("reviewer-cli"));
        let answer = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(
            (answer.status, answer.body.as_str()),
            (503, "budget_epoch_closed")
        );
        assert_eq!(world.anthropic.accepts(), 0);
    }
);

world_test!(
    a_full_admission_count_refuses_and_a_settled_attempt_still_counts,
    Cfg {
        admissions: 1,
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(52, Some("reviewer-cli"));
        let first = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(first.status, 200);
        let second = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(
            (second.status, second.body.as_str()),
            (503, "budget_admissions")
        );
        assert_eq!(world.anthropic.accepts(), 1);
    }
);

world_test!(
    a_full_outstanding_count_refuses_until_the_first_attempt_settles,
    Cfg {
        outstanding: 1,
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(53, Some("reviewer-cli"));
        let (release, hold) = mpsc::channel();
        world.anthropic.script(Script {
            hold: Some(hold),
            ..Script::ok(messages_reply(1, 1))
        });
        let (socket, bearer, authority) = (
            worker.lease.socket_path().to_owned(),
            worker.lease.bearer().to_owned(),
            world.anthropic.authority.clone(),
        );
        let first = thread::spawn(move || {
            raw_post(
                &socket,
                &bearer,
                &authority,
                "/v1/messages",
                "",
                &messages_body(100),
            )
        });
        while world.anthropic.accepts() == 0 {
            thread::sleep(Duration::from_millis(5));
        }
        // The first attempt is in flight (reserved and dispatched): a second is refused.
        let second = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(
            (second.status, second.body.as_str()),
            (503, "budget_outstanding")
        );
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap().status, 200);
        let third = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(
            third.status, 200,
            "the settled attempt freed its slot: {third:?}"
        );
    }
);

world_test!(
    a_regressed_window_and_an_unwritable_ledger_are_refused_with_the_routers_codes,
    Cfg {
        outstanding: 1,
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(54, Some("reviewer-cli"));
        // The ledger opens the next month's window, then wall time moves back before it.
        world.clock.wall.store(MONTH_NS, Ordering::SeqCst);
        world.control.tick().unwrap();
        world.clock.wall.store(0, Ordering::SeqCst);
        let regressed = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(
            (regressed.status, regressed.body.as_str()),
            (503, "budget_window_regressed")
        );
        world.clock.wall.store(MONTH_NS, Ordering::SeqCst);
        // An unwritable ledger refuses and leaks no slot (C = 1).
        let conn = world.sql();
        conn.execute_batch("ALTER TABLE budget_attempt RENAME TO budget_attempt_gone")
            .unwrap();
        let dead = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(
            (dead.status, dead.body.as_str()),
            (503, "budget_unavailable")
        );
        conn.execute_batch("ALTER TABLE budget_attempt_gone RENAME TO budget_attempt")
            .unwrap();
        let alive = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(alive.status, 200, "{alive:?}");
        assert_eq!(world.anthropic.accepts(), 1, "only the last call connected");
    }
);

// -- AC18, AC19: release only before the first request byte -------------------------------------

world_test!(
    a_failed_pending_write_releases_the_reservation_sends_nothing_and_answers_502,
    Cfg {
        outstanding: 1,
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(55, Some("reviewer-cli"));
        let conn = world.sql();
        conn.execute_batch(
            "CREATE TRIGGER pending_down BEFORE INSERT ON egress_attempt_pending \
             BEGIN SELECT RAISE(ABORT, 'down'); END;",
        )
        .unwrap();
        let answer = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(answer.status, 502, "{answer:?}");
        assert!(
            !answer.body.contains("down"),
            "the journal's error is never echoed"
        );
        assert!(world.anthropic.bodies().is_empty(), "nothing was forwarded");
        let rows = world.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].5, "not_dispatched");
        assert_eq!(
            world.log.budget_spend("reviewer-cli", "2023-11").unwrap(),
            0,
            "a released reservation is no longer spend"
        );
        conn.execute_batch("DROP TRIGGER pending_down").unwrap();
        let probe = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(probe.status, 200, "the slot was freed: {probe:?}");
    }
);

world_test!(
    a_refused_connect_releases_the_reservation_and_leaves_no_egress_row,
    Cfg {
        outstanding: 1,
        ..Cfg::default()
    },
    |world| {
        // A destination nothing listens on, bound as an Anthropic endpoint.
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().to_string()
        };
        world
            .handle
            .bind_provider(closed.clone().try_into().unwrap(), ProviderKind::Anthropic);
        let worker = world.worker_with(
            56,
            Some("reviewer-cli"),
            vec![(ProviderKind::Anthropic, MODEL.to_owned())],
            &[&closed],
        );
        let dead = raw_post(
            worker.lease.socket_path(),
            worker.lease.bearer(),
            &closed,
            "/v1/messages",
            "",
            &messages_body(100),
        );
        assert_eq!(dead.status, 502, "{dead:?}");
        let rows = world.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].5, "not_dispatched");
        assert_eq!(world.count("egress_attempt_pending"), 0);
        assert!(world.cost_frames().is_empty());
        let probe = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(probe.status, 200, "the slot was freed: {probe:?}");
    }
);

world_test!(
    after_the_first_byte_every_failure_stays_charged_at_the_reservation_and_frees_its_slot,
    Cfg {
        outstanding: 1,
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(57, Some("reviewer-cli"));
        let reservation = num(MAX_INPUT, 100);
        let cache_reply = |creation: &str, read: &str| {
            format!(
                "{{\"type\":\"message\",\"usage\":{{\"input_tokens\":1000,\"output_tokens\":500,\
                 \"cache_creation_input_tokens\":{creation},\"cache_read_input_tokens\":{read}}}}}"
            )
        };
        // (script, expected state, expected settled, expected cost-frame unknown reason)
        let cases: Vec<(Script, &str, Option<i64>, Option<UsageUnknownReason>)> = vec![
            // A provider failure status.
            (
                Script {
                    status: "500 Internal Server Error",
                    ..Script::ok("")
                },
                "unknown",
                None,
                Some(UsageUnknownReason::NotDelivered),
            ),
            // The upstream closes without answering after the request was written.
            (
                Script {
                    reset: true,
                    ..Script::ok("")
                },
                "unknown",
                None,
                Some(UsageUnknownReason::NotDelivered),
            ),
            // A reply cut short.
            (
                Script {
                    shortfall: 64,
                    ..Script::ok(messages_reply(1_000, 500))
                },
                "unknown",
                None,
                Some(UsageUnknownReason::Interrupted),
            ),
            // Complete usage, no cache keys: settled at the observed usage.
            (
                Script::ok(messages_reply(1_000, 500)),
                "settled",
                Some(num(1_000, 500)),
                None,
            ),
            // Anthropic cache tokens are billed on top of `input_tokens` (Q2 = B): priced at the
            // row's input rate for the budget, while the cost frame is unchanged.
            (
                Script::ok(cache_reply("300", "200")),
                "settled",
                Some(num(1_000 + 300 + 200, 500)),
                None,
            ),
            // A cache count that is not a count leaves the attempt charged.
            (
                Script::ok(cache_reply("\"many\"", "0")),
                "unknown",
                None,
                None,
            ),
            // A cache sum past `u32` leaves it charged.
            (
                Script::ok(cache_reply("4294967295", "4294967295")),
                "unknown",
                None,
                None,
            ),
        ];
        let mut seen = std::collections::BTreeSet::new();
        for (index, (script, state, settled, unknown)) in cases.into_iter().enumerate() {
            world.anthropic.script(script);
            let _ = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
            let rows = world.rows();
            // Every end freed the single outstanding slot: otherwise this call would have been
            // refused `budget_outstanding` and written no row.
            assert_eq!(rows.len(), index + 1, "case {index}: {rows:?}");
            let row = rows
                .iter()
                .find(|row| !seen.contains(&row.0))
                .unwrap()
                .clone();
            seen.insert(row.0.clone());
            assert_eq!(row.3, reservation, "case {index}");
            assert_eq!(row.5, state, "case {index}");
            assert_eq!(row.4, settled, "case {index}");
            let frame = world
                .cost_frames()
                .into_iter()
                .find(|frame| frame.attempt.as_deref() == Some(row.0.as_str()))
                .unwrap_or_else(|| panic!("case {index}: one cost frame for the attempt"));
            assert_eq!(frame.usage_unknown, unknown, "case {index}");
        }
        // The cache counts never reach a cost frame: tokens in are `input_tokens` only.
        let cached = world
            .cost_frames()
            .into_iter()
            .filter(|frame| frame.usage_unknown.is_none())
            .map(|frame| frame.body.payload.dimensions[&CostDimension::TokensIn])
            .collect::<Vec<_>>();
        assert_eq!(cached, [1_000; 4]);
        assert_eq!(world.count("egress_attempt_pending"), 0);
    }
);

world_test!(
    a_worker_that_leaves_before_the_reply_stays_charged_and_frees_its_slot,
    Cfg {
        outstanding: 1,
        ..Cfg::default()
    },
    |world| {
        let worker = world.worker(58, Some("reviewer-cli"));
        world.anthropic.script(Script {
            delay: Duration::from_millis(300),
            ..Script::ok(messages_reply(1_000, 500))
        });
        {
            let mut socket = UnixStream::connect(worker.lease.socket_path()).unwrap();
            let body = messages_body(100);
            write!(
                socket,
                "POST /{}/v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n",
                world.anthropic.authority,
                worker.lease.bearer(),
                body.len()
            )
            .unwrap();
            socket.write_all(&body).unwrap();
            while world.anthropic.accepts() == 0 {
                thread::sleep(Duration::from_millis(5));
            }
        }
        // The client is gone; the reply arrives later and cannot be delivered.
        let mut state = String::new();
        for _ in 0..100 {
            thread::sleep(Duration::from_millis(50));
            state = world
                .rows()
                .first()
                .map_or_else(String::new, |row| row.5.clone());
            if state == "unknown" {
                break;
            }
        }
        assert_eq!(
            state, "unknown",
            "charged at its reservation, never refunded"
        );
        let probe = worker.post(&world.anthropic, "/v1/messages", &messages_body(100));
        assert_eq!(probe.status, 200, "the slot was freed: {probe:?}");
    }
);

// -- AC2, AC3: the subject --------------------------------------------------------------------------

world_test!(
    two_class_names_charge_their_own_subject_in_either_launch_order,
    Cfg::default(),
    |world| {
        for (round, order) in [
            ("reviewer-cli", "auditor-cli"),
            ("auditor-cli", "reviewer-cli"),
        ]
        .into_iter()
        .enumerate()
        {
            let pids = [60 + 2 * round as u32, 61 + 2 * round as u32];
            let first = world.worker(pids[0], Some(order.0));
            let second = world.worker(pids[1], Some(order.1));
            assert_eq!(
                first
                    .post(&world.anthropic, "/v1/messages", &messages_body(10))
                    .status,
                200
            );
            assert_eq!(
                second
                    .post(&world.anthropic, "/v1/messages", &messages_body(10))
                    .status,
                200
            );
            let subjects: std::collections::BTreeMap<i64, String> =
                world.rows().into_iter().map(|row| (row.2, row.1)).collect();
            assert_eq!(subjects[&i64::from(pids[0])], order.0);
            assert_eq!(subjects[&i64::from(pids[1])], order.1);
            drop((first, second));
        }
    }
);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budgeted_worker_with_no_controller_bound_never_starts_and_mints_nothing() {
    let home = tempfile::tempdir().unwrap();
    let db = home.path().join("xdg/maos/audit/transparency.sqlite");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let log = Arc::new(TransparencyLogAdapter::open(&db, 0x3556).unwrap());
    let cancel = CancellationToken::new();
    let (handle, task) = EgressHandle::start(
        home.path().join("run"),
        log,
        cancel.clone(),
        worker_outbound_over(
            maos_domain::outbound::OutboundPolicy::strict(),
            &maos_domain::outbound_declaration::Declarations::default(),
        ),
    )
    .unwrap();
    let destination: maos_domain::host_grant::EgressDestination =
        "api.anthropic.com:443".to_owned().try_into().unwrap();
    let spawn = |subject: Option<String>| {
        handle.spawn(
            90,
            "worker-90",
            std::slice::from_ref(&destination),
            std::slice::from_ref(&destination),
            Credential::None,
            Duration::from_secs(60),
            None,
            Vec::new(),
            subject,
        )
    };
    assert!(spawn(Some("reviewer-cli".to_owned())).is_err());
    // Nothing was bound for the pid: an unbudgeted Worker of the same pid starts.
    let mut lease = spawn(None).expect("the failed spawn left no proxy and no bearer");
    lease.finish(true).unwrap();
    cancel.cancel();
    task.await.unwrap().unwrap();
}

// -- AC22: an unbudgeted Worker is metered exactly as before ------------------------------------------

world_test!(
    an_unbudgeted_worker_is_metered_as_before_and_never_touches_the_budget_ledger,
    Cfg::default(),
    |world| {
        // The class name has a policy entry, but this Worker's meter is bound to no subject.
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().to_string()
        };
        world
            .handle
            .bind_provider(closed.clone().try_into().unwrap(), ProviderKind::Anthropic);
        let worker = world.worker_with(
            70,
            None,
            vec![(ProviderKind::Anthropic, MODEL.to_owned())],
            &[&closed],
        );
        // An unpriced route and a model that is not the bound one are forwarded, not refused.
        let unlisted = worker.post(&world.anthropic, "/v1/complete", b"{}");
        assert_eq!(unlisted.status, 200, "{unlisted:?}");
        let any_model = worker.post(
            &world.anthropic,
            "/v1/messages",
            b"{\"model\":\"another\",\"max_tokens\":1}",
        );
        assert_eq!(any_model.status, 200, "{any_model:?}");
        // A connect failure writes no pending or cost row at all.
        let frames = world.cost_frames().len();
        let dead = raw_post(
            worker.lease.socket_path(),
            worker.lease.bearer(),
            &closed,
            "/v1/messages",
            "",
            &messages_body(1),
        );
        assert_eq!(dead.status, 502);
        assert_eq!(
            world.cost_frames().len(),
            frames,
            "no row for a failed connect"
        );
        assert_eq!(world.count("egress_attempt_pending"), 0);

        let frames = world.cost_frames();
        assert_eq!(frames.len(), 2);
        let reasons: Vec<_> = frames.iter().map(|frame| frame.usage_unknown).collect();
        assert!(reasons.contains(&Some(UsageUnknownReason::RouteUnmetered)));
        assert!(reasons.contains(&None));
        // The budget ledger saw nothing.
        let budget_rows: i64 = world
            .sql()
            .query_row("SELECT COUNT(*) FROM budget_attempt", [], |r| r.get(0))
            .unwrap();
        assert_eq!(budget_rows, 0);
    }
);

/// AC19 — an attempt whose pending record was confirmed but which stopped before its first request
/// byte (`StreamEnd::NotSent` after `dispatch`) releases its reservation, frees its slot and leaves
/// no pending row, instead of staying charged.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_attempt_stopped_after_the_pending_write_and_before_any_byte_releases_its_reservation() {
    use maos_bin::{
        egress_budget::Binding,
        egress_usage::{default_providers, WorkerMeter},
    };
    use maos_egress::{Attempt, BeginOutcome, StreamEnd, UsageSink};
    let world = World::start(Cfg::default()).await;
    world.log.egress_attempt_init().unwrap();
    let destination = default_providers()
        .into_iter()
        .find(|(_, kind)| *kind == ProviderKind::Anthropic)
        .unwrap()
        .0;
    let meter = WorkerMeter::new(
        Arc::clone(&world.log),
        61,
        None,
        default_providers(),
        vec![(ProviderKind::Anthropic, MODEL.to_owned())],
        0,
    )
    .with_budget(Binding {
        subject: "reviewer-cli".to_owned(),
        control: Arc::clone(&world.control),
    });
    let body = messages_body(100);
    let BeginOutcome::Metered(mut observer) = meter
        .begin(&Attempt {
            destination: &destination,
            method: "POST",
            route: "/v1/messages",
            body: &body,
            content_encoded: false,
        })
        .unwrap()
    else {
        panic!("a budgeted Worker's inference POST is metered");
    };
    observer.dispatch().unwrap();
    assert_eq!(world.rows()[0].5, "reserved");
    assert_eq!(world.count("egress_attempt_pending"), 1);
    observer.finish(StreamEnd::NotSent).unwrap();
    let rows = world.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].5, "not_dispatched",
        "released, not charged: {rows:?}"
    );
    assert_eq!(
        world.count("egress_attempt_pending"),
        0,
        "the pending record is closed"
    );
    world.stop().await;
}
