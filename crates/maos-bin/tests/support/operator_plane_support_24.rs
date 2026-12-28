//! Shared fixtures of the Epic 24 operator plane (Story 24.1 onward).
//!
//! Extracted verbatim from `operator_door_24_1.rs` (the production-listener rig: scripted or real
//! verifier, real Cedar admission, probe barriers, counting port, durable-row readers, the raw
//! HTTP wire) and `operator_oneshot_24_1.rs` (the real one-shot child harness over the installer
//! trust seam). Both suites and the epic's single hermetic exit `operator_plane_24.rs` include
//! this file with `#[path]`; each declares `mod shell_world;` at its crate root first.
#![allow(dead_code, unused_imports)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use maos_bin::operator_door::{BinPrivateOps, DoorProbe, OperatorDoor};
use maos_bin::operator_wiring::{OperatorAdmission, OperatorVerifier, VerifierFailure};
use maos_control::{
    AdmittedCommand, AuthnFailure, CommandAdmission, OperatorCommand, OperatorCommandPort,
    OperatorHttpConfig, OperatorHttpServer, OperatorOutcome, OperatorSubmission, ReplayLookup,
    SandboxReportSource, SubmitOutcome,
};
use maos_domain::invariants::i4::ApprovalDecision;
use maos_domain::ports::{
    ActorProjection, BearerAdmission, OperatorDecisionRecord, OperatorPrincipal, UtcNumericDate,
    VerifiedOperatorValidity,
};

use crate::shell_world;

pub(crate) const BOOT: u64 = 24_001;
pub(crate) const TOKEN: &str = "door-bearer-canary-5e1d03";
pub(crate) const IDP_A: &str = "https://idp-a.example";
pub(crate) const IDP_B: &str = "https://idp-b.example";
pub(crate) const SPIRIT: &str = "hello-spirit";
pub(crate) const GATE_WAIT: Duration = Duration::from_secs(60);

// ── principals and the scripted verifier ────────────────────────────────────

pub(crate) fn sso(issuer: &str, subject: &str) -> OperatorPrincipal {
    let validity = VerifiedOperatorValidity::from_verified_claims(
        issuer,
        "maos-door",
        subject,
        None,
        None,
        UtcNumericDate::from_secs(4_000_000_000).expect("date"),
    )
    .expect("validity");
    let verified = maos_domain::ports::identity_assertion::AuthenticatedPrincipal {
        subject: subject.into(),
        issuer: issuer.into(),
        audience: "maos-door".into(),
        attributes: HashMap::new(),
        validity: Some(validity),
    };
    OperatorPrincipal::human_sso(&verified, &[]).expect("human principal")
}

pub(crate) fn alice() -> OperatorPrincipal {
    sso(IDP_A, "alice")
}
pub(crate) fn bob() -> OperatorPrincipal {
    sso(IDP_A, "bob")
}
/// Same `sub` as Alice, another issuer: a different person.
pub(crate) fn mallory() -> OperatorPrincipal {
    sso(IDP_B, "alice")
}
pub(crate) fn bearer_principal() -> OperatorPrincipal {
    OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match())
}

pub(crate) struct Scripted {
    pub(crate) sso_on: bool,
    pub(crate) down: AtomicBool,
    pub(crate) table: HashMap<String, OperatorPrincipal>,
}

impl OperatorVerifier for Scripted {
    fn sso_configured(&self) -> bool {
        self.sso_on
    }

    fn verify(
        &self,
        assertion: &str,
        _allowed_attributes: &[&str],
    ) -> Result<Option<OperatorPrincipal>, VerifierFailure> {
        if !self.sso_on {
            return Ok(None);
        }
        if self.down.load(Ordering::SeqCst) {
            return Err(VerifierFailure::Unavailable);
        }
        self.table
            .get(assertion)
            .cloned()
            .map(Some)
            .ok_or(VerifierFailure::Invalid)
    }
}

// ── the bin-private ops: lifecycle journal succeeds; the Butler seam is scriptable ──────────

#[derive(Default)]
pub(crate) struct Ops {
    pub(crate) live_butler: AtomicBool,
    pub(crate) principal: Mutex<Option<String>>,
    pub(crate) picks: AtomicUsize,
}

#[async_trait]
impl BinPrivateOps for Ops {
    async fn append_lifecycle_journal(
        &self,
        _event: maos_domain::invariants::i10::LifecycleEvent,
        _spirit_id: &str,
    ) -> Result<PathBuf, String> {
        Ok(PathBuf::new())
    }

    async fn load_spirit(
        &self,
        _manifest: &Path,
        _pread: Option<Arc<String>>,
    ) -> Result<maos_bin::admission::Admitted, maos_bin::admission::AdmissionRefusal> {
        unreachable!("no vector here admits a Spirit");
    }

    async fn run_uninstall_cascade(
        &self,
        _spirit_id: &str,
        _door: maos_bin::operator_door::DoorUninstall,
    ) -> maos_bin::operator_door::UninstallOutcome {
        unreachable!("no vector here uninstalls");
    }

    async fn enforce_vetted_upgrade_precondition(
        &self,
        _spirit_id: &str,
        _target_manifest: &Path,
        _evidence: maos_bin::operator_door::UpgradeVetting<'_>,
    ) -> Result<(), String> {
        unreachable!("no vector here upgrades");
    }

    async fn upgrade_with_plan_guard(
        &self,
        _spirit_id: &str,
        _target_manifest: &Path,
        _original_target: &Path,
        _policy: maos_kernel_core::lifecycle::UpgradePolicy,
        _evidence: maos_bin::operator_door::UpgradeVetting<'_>,
    ) -> Result<serde_json::Value, maos_bin::operator_door::UpgradeFailure> {
        unreachable!("no vector here upgrades");
    }

    async fn create_migration_plan(
        &self,
        _spirit_id: &str,
        _from_version: &str,
        _target_manifest: &Path,
        _candidates: &[String],
    ) -> Result<serde_json::Value, String> {
        unreachable!("no vector here plans");
    }

    fn admitted_manifest(&self, _spirit_id: &str) -> Option<Arc<String>> {
        None
    }

    fn record_upgraded_manifest(&self, _spirit_id: &str, _text: &str) {}

    fn migration_plan_pending(&self, _spirit_id: &str) -> bool {
        false
    }

    fn butler_principal(&self) -> Option<String> {
        self.principal.lock().unwrap().clone()
    }

    fn is_live_butler(&self, _pid: u32) -> bool {
        self.live_butler.load(Ordering::SeqCst)
    }

    async fn option_pick(
        &self,
        _spirit_id: &str,
        _pid: u32,
        _pick: usize,
        _work_mode: &str,
    ) -> OperatorOutcome {
        self.picks.fetch_add(1, Ordering::SeqCst);
        // The 23.9 lane refusal the Butler seam answers: nothing was consumed.
        OperatorOutcome::Conflict {
            code: "pick_lane_busy".into(),
            detail: "the lane is busy; nothing was consumed".into(),
        }
    }
}

// ── the probe: barriers and write faults at the four boundaries ─────────────────────────────

#[derive(Default)]
pub(crate) struct Gate {
    pub(crate) state: Mutex<(bool, bool, bool)>, // (armed, entered, released)
    pub(crate) cv: Condvar,
}

impl Gate {
    pub(crate) fn arm(&self) {
        *self.state.lock().unwrap() = (true, false, false);
    }

    /// Called by the production boundary: park here while armed, until released.
    pub(crate) fn pass(&self) {
        let mut state = self.state.lock().unwrap();
        if !state.0 {
            return;
        }
        state.1 = true;
        self.cv.notify_all();
        let deadline = Instant::now() + GATE_WAIT;
        while !state.2 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            state = self.cv.wait_timeout(state, left).unwrap().0;
        }
    }

    pub(crate) fn wait_entered(&self) {
        let mut state = self.state.lock().unwrap();
        let deadline = Instant::now() + GATE_WAIT;
        while !state.1 {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the boundary was never reached");
            state = self.cv.wait_timeout(state, left).unwrap().0;
        }
    }

    pub(crate) fn release(&self) {
        self.state.lock().unwrap().2 = true;
        self.cv.notify_all();
    }
}

#[derive(Default)]
pub(crate) struct Probe {
    pub(crate) fail_decision: AtomicBool,
    pub(crate) fail_completion: AtomicBool,
    pub(crate) decision: Gate,
    pub(crate) before_start: Gate,
    pub(crate) after_start: Gate,
    pub(crate) completion: Gate,
    /// Every record the decision append saw, in order (also the failed ones).
    pub(crate) seen: Mutex<Vec<OperatorDecisionRecord>>,
}

impl DoorProbe for Probe {
    fn decision_append(&self, record: &OperatorDecisionRecord) -> Result<(), String> {
        self.seen.lock().unwrap().push(record.clone());
        self.decision.pass();
        if self.fail_decision.load(Ordering::SeqCst) {
            Err("injected decision append failure".into())
        } else {
            Ok(())
        }
    }

    fn before_start(&self, _operation_id: &str) {
        self.before_start.pass();
    }

    fn after_start(&self, _operation_id: &str) {
        self.after_start.pass();
    }

    fn completion_append(&self, _operation_id: &str) -> Result<(), String> {
        self.completion.pass();
        if self.fail_completion.load(Ordering::SeqCst) {
            Err("injected completion append failure".into())
        } else {
            Ok(())
        }
    }
}

// ── the counting port: every submission to the door goes through here ───────────────────────

pub(crate) struct Counting {
    pub(crate) door: Arc<OperatorDoor>,
    pub(crate) submits: AtomicUsize,
    /// Story 24.2 — authenticated inbox reads that reached the port.
    pub(crate) inbox_reads: AtomicUsize,
}

impl OperatorCommandPort for Counting {
    fn authenticate(
        &self,
        bearer: BearerAdmission,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        self.door.authenticate(bearer, assertion)
    }

    fn admit(&self, principal: &OperatorPrincipal, command: &OperatorCommand) -> CommandAdmission {
        self.door.admit(principal, command)
    }

    fn submit(
        &self,
        admitted: AdmittedCommand,
        command: OperatorCommand,
        deadline: Duration,
    ) -> OperatorSubmission {
        self.submits.fetch_add(1, Ordering::SeqCst);
        self.door.submit(admitted, command, deadline)
    }

    fn finished(&self, operation_id: &str, outcome: &SubmitOutcome) {
        self.door.finished(operation_id, outcome);
    }

    fn spirit_status(&self, spirit_id: &str) -> Option<maos_control::SpiritStatusRow> {
        self.door.spirit_status(spirit_id)
    }

    fn daemon_status(&self) -> maos_control::DaemonStatusRow {
        self.door.daemon_status()
    }

    fn orchestrator_status(&self, spirit_id: &str) -> Option<maos_control::OrchestratorStatusRow> {
        self.door.orchestrator_status(spirit_id)
    }

    fn applied_revocations(&self) -> Vec<maos_control::RevocationRow> {
        self.door.applied_revocations()
    }

    fn skills_status(&self, entry: Option<&str>, roots: &[String]) -> OperatorOutcome {
        self.door.skills_status(entry, roots)
    }

    fn agents(&self) -> Option<Vec<serde_json::Value>> {
        self.door.agents()
    }

    fn task_status(
        &self,
        principal: &OperatorPrincipal,
        task_id: &str,
    ) -> Result<Option<maos_control::TaskStatusRow>, String> {
        self.door.task_status(principal, task_id)
    }

    fn a2a_poll(
        &self,
        principal: &OperatorPrincipal,
        peer: &str,
        task_id: &str,
    ) -> Option<OperatorOutcome> {
        self.door.a2a_poll(principal, peer, task_id)
    }

    fn pending_approvals(
        &self,
        principal: &OperatorPrincipal,
    ) -> Option<Result<Vec<maos_control::PendingApprovalRow>, String>> {
        self.door.pending_approvals(principal)
    }

    fn pending_budget_halts(
        &self,
        principal: &OperatorPrincipal,
    ) -> Option<Result<Vec<maos_domain::budget::BudgetHaltRow>, String>> {
        self.door.pending_budget_halts(principal)
    }

    fn inbox(
        &self,
        principal: &OperatorPrincipal,
    ) -> Option<Result<maos_control::InboxSnapshot, ()>> {
        self.inbox_reads.fetch_add(1, Ordering::SeqCst);
        self.door.inbox(principal)
    }
}

pub(crate) struct NoSandbox;

impl SandboxReportSource for NoSandbox {
    fn sandbox_report(
        &self,
        _spirit_id: &str,
    ) -> Option<maos_domain::sandbox::SandboxInspectReport> {
        None
    }
}

// ── the rig ──────────────────────────────────────────────────────────────────────────────────

pub(crate) struct Rig {
    // Declared (and so dropped) in the order that keeps the listener ahead of the door.
    pub(crate) server: Option<OperatorHttpServer>,
    pub(crate) port: Arc<Counting>,
    pub(crate) door: Arc<OperatorDoor>,
    pub(crate) probe: Arc<Probe>,
    pub(crate) ops: Arc<Ops>,
    pub(crate) verifier: Arc<Scripted>,
    pub(crate) world: shell_world::KernelWorld,
    /// The scheduler the door drives (Story 24.3: the approval hold resolves instances from it).
    pub(crate) scheduler: Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
    pub(crate) rt: tokio::runtime::Runtime,
    pub(crate) _policy_dir: tempfile::TempDir,
    /// The composition's own admission, for the replay index the door records into.
    pub(crate) admission: Option<Arc<OperatorAdmission>>,
}

pub(crate) struct Setup {
    pub(crate) sso_on: bool,
    /// Cedar policy text; `None` leaves the operator policy unprovisioned.
    pub(crate) policy: Option<String>,
    /// Install admission at all (false: the door fails closed).
    pub(crate) admission: bool,
}

pub(crate) fn permit(actor: &OperatorPrincipal, action: &str, resource: &str) -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"{action}\", \
         resource == Operator::Resource::\"{resource}\");\n",
        actor.key()
    )
}

pub(crate) fn token_table() -> HashMap<String, OperatorPrincipal> {
    HashMap::from([
        ("alice-assertion".to_owned(), alice()),
        ("bob-assertion".to_owned(), bob()),
        ("mallory-assertion".to_owned(), mallory()),
    ])
}

pub(crate) fn rig(setup: Setup) -> Rig {
    rig_with(setup, None)
}

/// [`rig`] with a REAL (or otherwise caller-built) verifier in front of admission. The scripted
/// `Rig::verifier` is inert in this form.
pub(crate) fn rig_with_verifier(setup: Setup, verifier: Arc<dyn OperatorVerifier>) -> Rig {
    rig_with(setup, Some(verifier))
}

fn rig_with(setup: Setup, injected: Option<Arc<dyn OperatorVerifier>>) -> Rig {
    let world = shell_world::kernel_world(BOOT);
    let scheduler = shell_world::scheduler_with_hello(&world, BOOT);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime");
    let ops = Arc::new(Ops::default());
    let door = shell_world::unprovisioned_door_with_crypto(
        &world,
        &scheduler,
        rt.handle().clone(),
        BOOT,
        Arc::clone(&ops) as Arc<dyn BinPrivateOps>,
        Arc::new(maos_kernel_core::security::crypto::RingCryptoProvider),
        None,
    );
    let verifier = Arc::new(Scripted {
        sso_on: setup.sso_on,
        down: AtomicBool::new(false),
        table: token_table(),
    });
    let policy_dir = tempfile::tempdir().expect("policy dir");
    let mut installed: Option<Arc<OperatorAdmission>> = None;
    if setup.admission {
        let path = setup.policy.as_ref().map(|text| {
            let path = policy_dir.path().join("operator.cedar");
            std::fs::write(&path, text).expect("write the Cedar policy file");
            path
        });
        let admission = Arc::new(
            OperatorAdmission::from_boot(
                injected
                    .clone()
                    .unwrap_or_else(|| Arc::clone(&verifier) as Arc<dyn OperatorVerifier>),
                maos_bin::policy_gate::BootPolicy {
                    text: path.as_deref().map(|path| {
                        std::fs::read_to_string(path).expect("read the Cedar policy file")
                    }),
                    source: maos_bin::policy_gate::PolicySource::UnapprovedFile,
                    notices: Vec::new(),
                    served: None,
                },
            )
            .expect("operator admission"),
        );
        door.set_operator_admission(Arc::clone(&admission));
        installed = Some(admission);
    }
    let probe = Arc::new(Probe::default());
    door.set_probe(Arc::clone(&probe) as Arc<dyn DoorProbe>);
    let port = Arc::new(Counting {
        door: Arc::clone(&door),
        submits: AtomicUsize::new(0),
        inbox_reads: AtomicUsize::new(0),
    });
    let server = OperatorHttpServer::bind_with_commands(
        OperatorHttpConfig::loopback(TOKEN.into()),
        Arc::new(NoSandbox),
        None,
        None,
        None,
        Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
    )
    .expect("bind the production listener");
    Rig {
        server: Some(server),
        port,
        door,
        probe,
        ops,
        verifier,
        admission: installed,
        world,
        scheduler,
        rt,
        _policy_dir: policy_dir,
    }
}

impl Rig {
    pub(crate) fn addr(&self) -> SocketAddr {
        self.server.as_ref().expect("server").local_addr()
    }

    pub(crate) fn submits(&self) -> usize {
        self.port.submits.load(Ordering::SeqCst)
    }

    pub(crate) fn lifecycle(&self) -> String {
        self.door
            .spirit_status(SPIRIT)
            .expect("hello-spirit is loaded")
            .lifecycle_state
    }

    pub(crate) fn pending(&self) -> usize {
        self.door
            .orchestrator_status(SPIRIT)
            .expect("hello-spirit is loaded")
            .pending
    }

    pub(crate) fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.world.dir.path().join("transparency.sqlite"))
            .expect("open the audit store")
    }

    /// Every approval-log row, oldest first.
    pub(crate) fn approvals(&self) -> Vec<ApprovalDecision> {
        let db = self.db();
        let mut statement = db
            .prepare(
                "SELECT actor, target, capability, intent, decision, reasoning \
                 FROM approval_decision_log ORDER BY decision_id",
            )
            .expect("prepare");
        statement
            .query_map([], |row| {
                Ok(ApprovalDecision {
                    actor: row.get(0)?,
                    target: row.get(1)?,
                    capability: row.get(2)?,
                    intent: row.get(3)?,
                    decision: row.get::<_, i64>(4)? != 0,
                    reasoning: row.get(5)?,
                })
            })
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    }

    /// The operator admission rows (decision journal), oldest first.
    pub(crate) fn decisions(&self) -> Vec<OperatorDecisionRecord> {
        self.approvals()
            .iter()
            .filter_map(OperatorDecisionRecord::from_approval_decision)
            .collect()
    }

    /// Completion receipts as `(intent, payload)`, oldest first.
    pub(crate) fn completions(&self) -> Vec<(String, serde_json::Value)> {
        let db = self.db();
        let mut statement = db
            .prepare(
                "SELECT intent, payload_redacted FROM transparency_log \
                 WHERE kind = 4 AND intent LIKE 'operator.%' ORDER BY rowid",
            )
            .expect("prepare");
        statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .expect("query")
            .map(|row| {
                let (intent, payload) = row.expect("row");
                let value = serde_json::from_slice(&payload).expect("receipt is JSON");
                (intent, value)
            })
            .collect()
    }

    pub(crate) fn completion_of(&self, operation_id: &str) -> Option<(String, serde_json::Value)> {
        self.completions()
            .into_iter()
            .find(|(_, payload)| payload["operation_id"] == operation_id)
    }

    /// Everything durable, as one searchable string (approval rows + every TL intent/payload).
    pub(crate) fn everything(&self) -> String {
        let mut dump = String::new();
        for row in self.approvals() {
            dump.push_str(&format!("{row:?}\n"));
        }
        let db = self.db();
        let mut statement = db
            .prepare("SELECT intent, payload_redacted FROM transparency_log")
            .expect("prepare");
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .expect("query");
        for row in rows {
            let (intent, payload) = row.expect("row");
            dump.push_str(&intent);
            dump.push(' ');
            dump.push_str(&String::from_utf8_lossy(&payload));
            dump.push('\n');
        }
        dump
    }

    /// Wait for the server-side typed outcome of `operation_id` at the production boundary.
    pub(crate) fn outcome_of(&self, operation_id: &str) -> SubmitOutcome {
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            if let Some((_, outcome)) = self
                .door
                .observed_outcomes()
                .into_iter()
                .find(|(id, _)| id == operation_id)
            {
                return outcome;
            }
            assert!(
                Instant::now() < deadline,
                "no server-side outcome for {operation_id}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(crate) fn drain(&self) {
        self.rt.block_on(self.door.drain_started_tasks());
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // Listener first: its pool workers hold port clones.
        if let Some(mut server) = self.server.take() {
            server.shutdown();
        }
    }
}

// ── the wire ─────────────────────────────────────────────────────────────────────────────────

pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: String,
}

impl Reply {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {:?}", self.body))
    }

    pub(crate) fn error(&self) -> String {
        self.json()["error"].as_str().unwrap_or("").to_owned()
    }
}

pub(crate) fn parse(raw: &[u8]) -> Reply {
    let text = String::from_utf8_lossy(raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line in {text:?}"));
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect();
    Reply {
        status,
        headers,
        body: body.to_owned(),
    }
}

pub(crate) fn send_raw(addr: SocketAddr, raw: &[u8]) -> Reply {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream.write_all(raw).expect("write");
    stream.flush().expect("flush");
    stream
        .set_read_timeout(Some(Duration::from_secs(90)))
        .expect("timeout");
    let mut reply = Vec::new();
    let _ = stream.read_to_end(&mut reply);
    parse(&reply)
}

/// One request: `headers` verbatim (the caller supplies every header it wants, including the
/// bearer and any `Content-Length`), then `body`.
pub(crate) fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Vec<u8> {
    let mut text = format!("{method} {path} HTTP/1.1\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("Connection: close\r\n\r\n");
    text.push_str(body);
    text.into_bytes()
}

pub(crate) fn bearer_header() -> String {
    format!("Bearer {TOKEN}")
}

/// A well-framed authenticated request as `who` (`None`: bearer only, no assertion header).
pub(crate) fn call(rig: &Rig, method: &str, path: &str, who: Option<&str>, body: &str) -> Reply {
    let bearer = bearer_header();
    let length = body.len().to_string();
    let mut headers = vec![
        ("Authorization", bearer.as_str()),
        ("Content-Type", "application/json"),
        ("Content-Length", length.as_str()),
    ];
    if let Some(assertion) = who {
        headers.push(("X-Maos-Operator-Assertion", assertion));
    }
    send_raw(rig.addr(), &request(method, path, &headers, body))
}

pub(crate) fn pause(rig: &Rig, who: Option<&str>) -> Reply {
    call(rig, "POST", &format!("/v1/spirits/{SPIRIT}/pause"), who, "")
}

pub(crate) fn resume(rig: &Rig, who: Option<&str>) -> Reply {
    call(
        rig,
        "POST",
        &format!("/v1/spirits/{SPIRIT}/resume"),
        who,
        "",
    )
}

pub(crate) fn sso_rig(policy: String) -> Rig {
    rig(Setup {
        sso_on: true,
        policy: Some(policy),
        admission: true,
    })
}

pub(crate) fn assert_nothing_happened(rig: &Rig, why: &str) {
    assert_eq!(rig.submits(), 0, "{why}: nothing may be submitted");
    assert_eq!(rig.lifecycle(), "Running", "{why}: the Spirit is untouched");
    assert!(rig.decisions().is_empty(), "{why}: no decision row either");
    assert!(rig.completions().is_empty(), "{why}: no receipt");
}

/// Real one-shot children over the installer trust seam (unix + `network` only).
#[cfg(all(feature = "network", unix))]
pub(crate) mod children {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::process::{Command, Output};

    use maos_bin::operator_oneshot::EXIT_TRUST;
    use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
    use serde_json::Value;

    use crate::operator_trust_fixture_24_1::InstalledTrust;

    pub(crate) const BEARER: &str = "installer-pinned-door-bearer";
    pub(crate) const BAD_BEARER: &str = "caller-chosen-bearer-canary-9c41";
    pub(crate) const ASSERTION_CANARY: &str = "eyJcanary.ZZassertioncanary7e2.sigcanary-4410";
    pub(crate) const PRINCIPAL: &str = "held-principal";
    pub(crate) const TENANT: &str = "team-a";
    pub(crate) const PID: u32 = 7;
    pub(crate) const KEY: &str = "key-1";

    pub(crate) struct Child {
        pub(crate) tmp: tempfile::TempDir,
        pub(crate) data_home: PathBuf,
        pub(crate) assertion_file: PathBuf,
    }

    impl Child {
        pub(crate) fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let data_home = tmp.path().join("data");
            let memory = tmp.path().join("memory");
            fs::create_dir_all(&data_home).unwrap();
            fs::create_dir_all(&memory).unwrap();
            let key = tmp.path().join("audit-signing.key");
            fs::write(&key, hex::encode([0x5bu8; 32])).unwrap();
            fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
            let assertion_file = tmp.path().join("assertion.jwt");
            fs::write(&assertion_file, ASSERTION_CANARY).unwrap();
            fs::set_permissions(&assertion_file, fs::Permissions::from_mode(0o600)).unwrap();
            Self {
                tmp,
                data_home,
                assertion_file,
            }
        }

        pub(crate) fn audit_db(&self) -> PathBuf {
            self.data_home
                .join("maos")
                .join("audit")
                .join("transparency.sqlite")
        }

        /// A held principal in the child's real store.
        pub(crate) fn seed_hold(&self) {
            let db = self.audit_db();
            fs::create_dir_all(db.parent().unwrap()).unwrap();
            let log = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).unwrap();
            log.place_legal_hold(PRINCIPAL, "case", None, 1).unwrap();
        }

        pub(crate) fn holds(&self) -> usize {
            maos_audit::list_legal_holds_readonly(&self.audit_db())
                .unwrap()
                .len()
        }

        /// Operator decision rows (`legal_hold.*` / `collective.*`) in the child's real log.
        pub(crate) fn decision_rows(&self) -> i64 {
            let db = self.audit_db();
            if !db.exists() {
                return 0;
            }
            let conn = rusqlite::Connection::open_with_flags(
                &db,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            conn.query_row(
                "SELECT count(*) FROM approval_decision_log \
                 WHERE capability LIKE 'legal_hold.%' OR capability LIKE 'collective.%'",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0)
        }

        pub(crate) fn command(&self, mode: &str) -> Command {
            let mut command = Command::new(env!("CARGO_BIN_EXE_maos"));
            command
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .env("HOME", self.tmp.path())
                .env("XDG_CONFIG_HOME", self.tmp.path().join("config"))
                .env("XDG_DATA_HOME", &self.data_home)
                .env("MAOS_MEMORY_ROOT", self.tmp.path().join("memory"))
                .env("MAOS_AUDIT_KEY", self.tmp.path().join("audit-signing.key"))
                .env("MAOS_NOTIFY_DISABLE", "1")
                .env("MAOS_ONE_SHOT", mode);
            match mode {
                "legal-hold-release" => {
                    command.env("MAOS_LEGAL_HOLD_PRINCIPAL", PRINCIPAL);
                }
                _ => {
                    command
                        .env("MAOS_LOOM_HOME_TEAM", TENANT)
                        .env("MAOS_COLLECTIVE_ERASE_PID", PID.to_string())
                        .env("MAOS_COLLECTIVE_ERASE_NAMESPACE", "default")
                        .env("MAOS_COLLECTIVE_ERASE_KEY", KEY);
                }
            }
            command
        }

        /// The caller offers every credential channel there is, with canaries.
        pub(crate) fn with_credentials(&self, mut command: Command) -> Command {
            command
                .env("MAOS_OPERATOR_BEARER_TOKEN", BAD_BEARER)
                .env("MAOS_OPERATOR_ASSERTION_FILE", &self.assertion_file);
            command
        }
    }

    pub(crate) const PERMISSIVE: &str = "permit(principal, action, resource);";

    pub(crate) const MODES: [&str; 2] = ["legal-hold-release", "collective-erase"];

    pub(crate) fn stdout_code(output: &Output) -> String {
        let text = String::from_utf8_lossy(&output.stdout);
        let last = text.lines().last().unwrap_or_default();
        serde_json::from_str::<Value>(last)
            .ok()
            .and_then(|value| value["code"].as_str().map(str::to_owned))
            .unwrap_or_else(|| {
                format!("<no typed refusal; stdout={text:?}; stderr={:?}>", {
                    String::from_utf8_lossy(&output.stderr)
                })
            })
    }

    pub(crate) fn assert_trust_refusal(output: &Output, expected_code: Option<&str>, what: &str) {
        let code = stdout_code(output);
        assert_eq!(
            output.status.code(),
            Some(EXIT_TRUST),
            "{what}: expected the trust exit, got {:?} ({code}; stderr {:?})",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        match expected_code {
            Some(expected) => assert_eq!(code, expected, "{what}"),
            None => assert!(code.starts_with("operator_trust_"), "{what}: {code}"),
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!("maos: {code}")),
            "{what}: the refusal is printed with its code: {stderr}"
        );
    }

    pub(crate) fn assert_no_canary(child: &Child, output: &Output, what: &str) {
        for canary in [BAD_BEARER, ASSERTION_CANARY] {
            for stream in [&output.stdout, &output.stderr] {
                assert!(
                    !String::from_utf8_lossy(stream).contains(canary),
                    "{what}: credential canary in child output"
                );
            }
        }
        let audit_dir = child.audit_db().parent().unwrap().to_owned();
        if let Ok(entries) = fs::read_dir(&audit_dir) {
            for entry in entries.flatten() {
                let bytes = fs::read(entry.path()).unwrap_or_default();
                for canary in [BAD_BEARER, ASSERTION_CANARY] {
                    assert!(
                        !bytes
                            .windows(canary.len())
                            .any(|window| window == canary.as_bytes()),
                        "{what}: credential canary in the journal file {:?}",
                        entry.path()
                    );
                }
            }
        }
    }

    impl Child {
        pub(crate) fn install(&self, policy: &str) -> InstalledTrust {
            let store = self.audit_db().parent().unwrap().to_owned();
            fs::create_dir_all(&store).unwrap();
            InstalledTrust::install(self.tmp.path(), &store, BEARER, policy)
        }

        pub(crate) fn run_as(
            &self,
            mode: &str,
            trust: &InstalledTrust,
            bearer: Option<&str>,
        ) -> Output {
            let mut command = self.command(mode);
            match bearer {
                Some(bearer) => trust.apply(&mut command, bearer),
                None => {
                    trust.apply(&mut command, "unused");
                    command.env_remove("MAOS_OPERATOR_BEARER_TOKEN");
                }
            }
            command.output().expect("run the child")
        }
    }

    pub(crate) fn assert_typed(output: &Output, code: &str, exit: i32, what: &str) {
        assert_eq!(
            (stdout_code(output), output.status.code()),
            (code.to_owned(), Some(exit)),
            "{what}: stderr {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(all(feature = "network", unix))]
pub(crate) use children::*;
