#![forbid(unsafe_code)]

//! Story 23.9 S1d — the kernel MCP adapter's write path (`call_write`), its
//! recheck paths and the typed-error pass-through.
//!
//! The fake `McpClient` implements `prepare_write`/`send`. Audit failures are
//! real: the log is file-backed and a second SQLite connection either drops the
//! table (a failing append) or holds the write lock (a barrier inside an append).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::crypto::{CryptoError, CryptoProvider};
use maos_domain::ports::mcp::{
    ArmRefused, AuditState, CallId, CallScope, Channel, ClaimStage, IntentState, McpAttribution,
    McpCallResponse, McpClientPort, McpError, McpTransportId, NotDispatchedReason, Outcome,
    TerminalKind, UnknownDetail, WritePermit,
};
use maos_kernel_core::capability::cap_policy::{
    decision::TrustTier, ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_quota::CapQuotaTracker;
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::{cap_audit, CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::iac::transparency_log::FrameFilter;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::mcp::{
    ExtractError, McpClientAdapter, OperationClass, WriteContext, WriteFault,
};
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_kernel_core::telemetry::TelemetryStreamAdapter;
use rusqlite::Connection;

const PID: u32 = 7;
const SERVER: &str = "srv";
const TOOL: &str = "create_issue";
const INTENT_ROW: &str = "mcp:srv/create_issue#intent";
const SUCCESS_ROW: &str = "mcp:srv/create_issue";
const UNKNOWN_ROW: &str = "mcp:srv/create_issue#unknown";
const NOT_DISPATCHED_ROW: &str = "mcp:srv/create_issue#not_dispatched";
const SERVER_ERROR_ROW: &str = "mcp:srv/create_issue#server_error";

struct XorCrypto;

impl CryptoProvider for XorCrypto {
    fn verify_signature(&self, _pk: &[u8], _msg: &[u8], _sig: &[u8]) -> Result<(), CryptoError> {
        Ok(())
    }
    fn seal_for_export(
        &self,
        _k: &[u8],
        _n: &[u8],
        _a: &[u8],
        p: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        Ok(p.to_vec())
    }
    fn sign_capability_token(&self, _sk: &[u8], bytes: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut sig = [0u8; 64];
        for (i, b) in bytes.iter().enumerate() {
            sig[i % 64] ^= *b;
        }
        Ok(sig.to_vec())
    }
}

type SendFn = Arc<dyn Fn(WritePermit) -> Result<McpCallResponse, McpError> + Send + Sync>;
type ReadFn = Box<dyn Fn() -> Result<McpCallResponse, McpError> + Send + Sync>;

fn response(is_error: bool) -> McpCallResponse {
    McpCallResponse::new(
        serde_json::json!({"id": 1}),
        is_error,
        McpAttribution::new(SERVER.into(), McpTransportId::Stdio, TOOL.into()),
    )
}

fn not_dispatched(r: NotDispatchedReason) -> McpError {
    McpError::NotDispatched(r)
}

fn extract(r: &McpCallResponse) -> Result<serde_json::Value, ExtractError> {
    Ok(r.content.clone())
}

/// What `prepare_write` hands back.
struct Prepared {
    send: SendFn,
    sends: Arc<AtomicUsize>,
}

impl maos_mcp::PreparedWrite for Prepared {
    fn send(self: Box<Self>, permit: WritePermit) -> Result<McpCallResponse, McpError> {
        self.sends.fetch_add(1, Ordering::SeqCst);
        (self.send)(permit)
    }
}

struct Fake {
    prepares: AtomicUsize,
    reads: AtomicUsize,
    sends: Arc<AtomicUsize>,
    send: SendFn,
    prepare_err: Mutex<Option<McpError>>,
    prepare_hook: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    read: Mutex<Option<ReadFn>>,
}

impl maos_mcp::McpClient for Fake {
    fn call(&self, _s: &str, _t: &str, _a: serde_json::Value) -> Result<McpCallResponse, McpError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        match self.read.lock().unwrap().as_ref() {
            Some(read) => read(),
            None => Ok(response(false)),
        }
    }

    fn prepare_write(
        &self,
        _s: &str,
        _t: &str,
        _a: serde_json::Value,
    ) -> Result<Box<dyn maos_mcp::PreparedWrite>, McpError> {
        self.prepares.fetch_add(1, Ordering::SeqCst);
        if let Some(hook) = self.prepare_hook.lock().unwrap().as_ref() {
            hook();
        }
        if let Some(e) = self.prepare_err.lock().unwrap().take() {
            return Err(e);
        }
        Ok(Box::new(Prepared {
            send: Arc::clone(&self.send),
            sends: Arc::clone(&self.sends),
        }))
    }
}

struct Rig {
    adapter: Arc<McpClientAdapter>,
    fake: Arc<Fake>,
    tl: Arc<TransparencyLogAdapter>,
    registry: Arc<CapabilityRegistryAdapter>,
    scope: CallScope,
    ctx: WriteContext,
    faults: Arc<Mutex<Vec<WriteFault>>>,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

/// A send that follows the contract: validates the permit, sets the marker
/// (`begin_write`) and answers.
fn answer(scope: &CallScope, is_error: bool) -> SendFn {
    let scope = scope.clone();
    Arc::new(move |permit| {
        assert_eq!(permit.scope_id(), scope.id(), "permit belongs to the scope");
        scope
            .begin_write(Channel::Resource)
            .map_err(|_| not_dispatched(NotDispatchedReason::Cancelled))?;
        Ok(response(is_error))
    })
}

impl Rig {
    fn new(class: OperationClass, make_send: impl FnOnce(&CallScope, &Path) -> SendFn) -> Self {
        init_monotonic_base();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.db");
        let tl = Arc::new(TransparencyLogAdapter::open(&path, 7).unwrap());

        let policy = Arc::new(PolicyTable::new());
        let mut inner = PolicyTableInner::default();
        inner.manifest_scopes.insert(
            PID,
            ManifestCapabilityScope {
                scopes: vec![Scope::McpCall {
                    server: SERVER.into(),
                    tool: TOOL.into(),
                }],
                declared_tier: SandboxTier(0),
                trust_tier: TrustTier::Verified,
            },
        );
        policy.update(inner);
        let (audit, mut drain) = cap_audit::channel();
        std::thread::spawn(move || while drain.blocking_recv().is_some() {});
        let registry = Arc::new(CapabilityRegistryAdapter::new(
            Arc::new(XorCrypto),
            Ed25519SigningKey::new([0x23; 32]),
            0x23_09,
            policy,
            audit,
            CapQuotaTracker::new(),
            Arc::new(WorkingMemoryStore::new()),
            Arc::new(TelemetryStreamAdapter::default()),
        ));
        let token: CapabilityToken = registry
            .issue_with_mediation(
                PID,
                Scope::McpCall {
                    server: SERVER.into(),
                    tool: TOOL.into(),
                },
                60,
                [0u8; 32],
                IntentClass::Standard,
            )
            .unwrap();

        let scope = CallScope::new(
            Instant::now() + Duration::from_secs(60),
            true,
            CallId::generate(),
        );
        let fake = Arc::new(Fake {
            prepares: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
            sends: Arc::new(AtomicUsize::new(0)),
            send: make_send(&scope, &path),
            prepare_err: Mutex::new(None),
            prepare_hook: Mutex::new(None),
            read: Mutex::new(None),
        });
        let faults = Arc::new(Mutex::new(Vec::new()));
        let sink_faults = Arc::clone(&faults);
        let adapter = Arc::new(
            McpClientAdapter::with_class(
                fake.clone(),
                Arc::clone(&registry),
                Arc::clone(&tl),
                Arc::new(IacRtMetrics::new()),
                class,
            )
            .with_fault_sink(Arc::new(move |f: WriteFault| {
                sink_faults.lock().unwrap().push(f)
            })),
        );
        let ctx = WriteContext {
            token,
            server: SERVER.into(),
            tool: TOOL.into(),
            args: serde_json::json!({"title": "t"}),
        };
        Self {
            adapter,
            fake,
            tl,
            registry,
            scope,
            ctx,
            faults,
            path,
            _dir: dir,
        }
    }

    fn call_write(&self) -> Result<serde_json::Value, McpError> {
        self.adapter
            .call_write(&self.scope, self.ctx.clone(), &extract)
    }

    /// Intents of every row of this write, in insertion order.
    fn rows(&self) -> Vec<String> {
        self.tl
            .query_frames(FrameFilter {
                correlation_id: Some(self.scope.call_id().as_str().to_owned()),
                order_by_insertion: true,
                ..FrameFilter::default()
            })
            .unwrap()
            .into_iter()
            .map(|e| e.intent)
            .collect()
    }

    fn sends(&self) -> usize {
        self.fake.sends.load(Ordering::SeqCst)
    }

    fn faults(&self) -> Vec<WriteFault> {
        self.faults.lock().unwrap().clone()
    }
}

fn write_rig(make_send: impl FnOnce(&CallScope, &Path) -> SendFn) -> Rig {
    Rig::new(OperationClass::Write, make_send)
}

fn drop_table(path: &Path) {
    Connection::open(path)
        .unwrap()
        .execute_batch("DROP TABLE transparency_log;")
        .unwrap();
}

/// Holds the log's write lock from a second connection; releasing lets the
/// blocked append (busy timeout 5 s) proceed.
struct WriteLock(Connection);

impl WriteLock {
    fn take(path: &Path) -> Self {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
        Self(conn)
    }
    fn release(self) {
        self.0.execute_batch("COMMIT;").unwrap();
    }
}

fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(3);
    while !cond() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::yield_now();
    }
}

fn unknown(audit: AuditState) -> McpError {
    McpError::RemoteOutcomeUnknown(UnknownDetail { audit })
}

fn same(a: &McpError, b: &McpError) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

// ---------------------------------------------------------------- read path

/// Bug caught: the Read recheck is dropped, so a Spirit paused mid-call still
/// receives the response.
#[test]
fn read_recheck_refuses_after_a_pause_during_the_call() {
    let rig = Rig::new(OperationClass::Read, |s, _| answer(s, false));
    let registry = Arc::clone(&rig.registry);
    *rig.fake.read.lock().unwrap() = Some(Box::new(move || {
        registry.set_paused(PID, true);
        Ok(response(false))
    }));
    let err = rig
        .adapter
        .call(&rig.ctx.token, SERVER, TOOL, serde_json::json!({}))
        .unwrap_err();
    assert!(matches!(err, McpError::CapabilityDenied { .. }), "{err:?}");
}

/// Bug caught: the two typed variants fall into the wildcard and flatten to
/// `Transport(text)`, so the door can no longer tell not-dispatched from unknown.
#[test]
fn read_adapter_passes_both_typed_errors_through_unflattened() {
    let scripted_errors: [fn() -> McpError; 2] = [
        || not_dispatched(NotDispatchedReason::NoScopedTransport),
        || unknown(AuditState::IntentOnly),
    ];
    for make in scripted_errors {
        let scripted = make();
        let rig = Rig::new(OperationClass::Read, |s, _| answer(s, false));
        *rig.fake.read.lock().unwrap() = Some(Box::new(move || Err(make())));
        let err = rig
            .adapter
            .call(&rig.ctx.token, SERVER, TOOL, serde_json::json!({}))
            .unwrap_err();
        assert!(same(&err, &scripted), "flattened: {err:?}");
    }
}

/// Bug caught: a read adapter can reach the write path (or a write adapter the
/// unarmed read path), bypassing the intent row and the permit.
#[test]
fn classes_do_not_cross() {
    let read = Rig::new(OperationClass::Read, |s, _| answer(s, false));
    let err = read.call_write().unwrap_err();
    assert!(
        same(&err, &not_dispatched(NotDispatchedReason::ScopeRefused)),
        "{err:?}"
    );
    assert_eq!(read.fake.prepares.load(Ordering::SeqCst), 0);
    assert!(read.rows().is_empty());

    let write = write_rig(|s, _| answer(s, false));
    let err = write
        .adapter
        .call(&write.ctx.token, SERVER, TOOL, serde_json::json!({}))
        .unwrap_err();
    assert!(
        same(&err, &not_dispatched(NotDispatchedReason::ScopeRefused)),
        "{err:?}"
    );
    assert_eq!(write.fake.reads.load(Ordering::SeqCst), 0);
}

// ------------------------------------------------------------- write: answers

/// Bug caught: the intent row is appended after (or without) the send, or the rows
/// do not share the canonical call id. The send closure observes the log.
#[test]
fn intent_row_exists_before_the_first_byte_and_rows_share_the_call_id() {
    let seen_at_send: Arc<Mutex<Option<i64>>> = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&seen_at_send);
    let rig = write_rig(move |scope, path| {
        let scope = scope.clone();
        let path = path.to_owned();
        let inner = answer(&scope, false);
        Arc::new(move |permit| {
            // Read through a second connection: the adapter's own log is idle here.
            let conn = Connection::open(&path).unwrap();
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM transparency_log WHERE correlation_id = ?1 AND intent = ?2",
                    [scope.call_id().as_str(), INTENT_ROW],
                    |r| r.get(0),
                )
                .unwrap();
            *seen.lock().unwrap() = Some(n);
            inner(permit)
        })
    });
    // (the send closure above recorded what the log held at send time)
    let value = rig.call_write().expect("answered");
    assert_eq!(value, serde_json::json!({"id": 1}));
    assert_eq!(
        seen_at_send.lock().unwrap().clone(),
        Some(1),
        "one intent row must exist when send runs"
    );
    assert_eq!(rig.rows(), vec![INTENT_ROW, SUCCESS_ROW]);
    // No stray McpInvocation row under another correlation.
    let all = rig
        .tl
        .query_frames(FrameFilter {
            kind: Some(maos_kernel_core::iac::transparency_log::FrameKind::McpInvocation),
            ..FrameFilter::default()
        })
        .unwrap();
    assert_eq!(all.len(), 2);
    assert!(all
        .iter()
        .all(|e| e.correlation_id.as_deref() == Some(rig.scope.call_id().as_str())));
    assert_eq!(rig.scope.terminal(), Some(Outcome::Returned));
    assert_eq!(rig.sends(), 1);
    assert!(rig.faults().is_empty());
}

/// Bug caught: an MCP `isError` answer is treated as a transport failure; it is a
/// returned answer with the ordinary success-form row.
#[test]
fn tool_error_answer_is_returned_with_the_success_form_row() {
    let rig = write_rig(|s, _| answer(s, true));
    assert!(rig.call_write().is_ok());
    assert_eq!(rig.rows(), vec![INTENT_ROW, SUCCESS_ROW]);
    assert_eq!(rig.scope.terminal(), Some(Outcome::Returned));
}

/// Bug caught: the post-return recheck is missing on the write path, so a Spirit
/// paused mid-call receives content; `extract` must not run either.
#[test]
fn write_recheck_failure_is_unknown_and_skips_extract() {
    let cell: Arc<Mutex<Option<Arc<CapabilityRegistryAdapter>>>> = Arc::new(Mutex::new(None));
    let c2 = Arc::clone(&cell);
    let rig = write_rig(move |scope, _| {
        let inner = answer(scope, false);
        Arc::new(move |p| {
            let r = inner(p);
            c2.lock().unwrap().as_ref().unwrap().set_paused(PID, true);
            r
        })
    });
    *cell.lock().unwrap() = Some(Arc::clone(&rig.registry));
    let called = AtomicUsize::new(0);
    let counting = |r: &McpCallResponse| {
        called.fetch_add(1, Ordering::SeqCst);
        extract(r)
    };
    let err = rig
        .adapter
        .call_write(&rig.scope, rig.ctx.clone(), &counting)
        .unwrap_err();
    assert!(same(&err, &unknown(AuditState::Recorded)), "{err:?}");
    assert_eq!(called.load(Ordering::SeqCst), 0);
    assert_eq!(rig.rows(), vec![INTENT_ROW, UNKNOWN_ROW]);
    assert_eq!(
        rig.scope.terminal(),
        Some(Outcome::Unknown(AuditState::Recorded))
    );
}

/// Bug caught: extraction failure after an answer logs a success row, or returns
/// `Transport`; the write was sent, so it is unknown with an `#unknown` row.
#[test]
fn extract_failure_is_unknown_not_success() {
    let rig = write_rig(|s, _| answer(s, false));
    let err = rig
        .adapter
        .call_write::<()>(&rig.scope, rig.ctx.clone(), &|_| Err(ExtractError))
        .unwrap_err();
    assert!(same(&err, &unknown(AuditState::Recorded)), "{err:?}");
    assert_eq!(rig.rows(), vec![INTENT_ROW, UNKNOWN_ROW]);
}

/// Bug caught: a matching JSON-RPC error is flattened or mislabeled; it is a
/// returned answer with a `#server_error` row.
#[test]
fn json_rpc_error_is_returned_with_a_server_error_row() {
    let rig = write_rig(|scope, _| {
        let scope = scope.clone();
        Arc::new(move |_| {
            scope.begin_write(Channel::Resource).unwrap();
            Err(McpError::ServerError {
                code: -32000,
                message: "boom".into(),
            })
        })
    });
    let err = rig.call_write().unwrap_err();
    assert!(
        matches!(err, McpError::ServerError { code: -32000, .. }),
        "{err:?}"
    );
    assert_eq!(rig.rows(), vec![INTENT_ROW, SERVER_ERROR_ROW]);
    assert_eq!(rig.scope.terminal(), Some(Outcome::Returned));
}

/// Bug caught: the `#server_error` close skips the P7 recheck, so a Spirit paused after the
/// JSON-RPC error still gets a definitive answer; it must be unknown with an `#unknown` row.
/// Plant: drop `&& self.capability.recheck(&ctx.token).is_ok()` from `call_write`'s `ServerError` arm.
#[test]
fn server_error_recheck_failure_is_unknown() {
    let cell: Arc<Mutex<Option<Arc<CapabilityRegistryAdapter>>>> = Arc::new(Mutex::new(None));
    let c2 = Arc::clone(&cell);
    let rig = write_rig(move |scope, _| {
        let scope = scope.clone();
        Arc::new(move |_| {
            scope.begin_write(Channel::Resource).unwrap();
            c2.lock().unwrap().as_ref().unwrap().set_paused(PID, true);
            Err(McpError::ServerError {
                code: -32000,
                message: "boom".into(),
            })
        })
    });
    *cell.lock().unwrap() = Some(Arc::clone(&rig.registry));
    let err = rig.call_write().unwrap_err();
    assert!(same(&err, &unknown(AuditState::Recorded)), "{err:?}");
    assert_eq!(rig.sends(), 1);
    assert_eq!(rig.rows(), vec![INTENT_ROW, UNKNOWN_ROW]);
    assert_eq!(
        rig.scope.terminal(),
        Some(Outcome::Unknown(AuditState::Recorded))
    );
}

/// Bug caught: a matching JSON-RPC error is reported as a definitive answer although its
/// `#server_error` row failed; only the intent row exists, so the reply is unknown/`IntentOnly`.
/// Plant: `Ok(_) => Err(e)` in `call_write`'s `ServerError` arm.
#[test]
fn server_error_row_failure_is_unknown_intent_only() {
    let rig = write_rig(|scope, path| {
        let scope = scope.clone();
        let path = path.to_owned();
        Arc::new(move |_| {
            scope.begin_write(Channel::Resource).unwrap();
            Connection::open(&path)
                .unwrap()
                .execute_batch(
                    "CREATE TRIGGER no_server_error BEFORE INSERT ON transparency_log \
                     WHEN NEW.intent LIKE '%#server_error' \
                     BEGIN SELECT RAISE(ABORT, 'no'); END;",
                )
                .unwrap();
            Err(McpError::ServerError {
                code: -32000,
                message: "boom".into(),
            })
        })
    });
    let err = rig.call_write().unwrap_err();
    assert!(same(&err, &unknown(AuditState::IntentOnly)), "{err:?}");
    assert_eq!(rig.sends(), 1);
    assert_eq!(rig.rows(), vec![INTENT_ROW]);
    assert_eq!(rig.faults(), vec![WriteFault::OutcomeUnrecorded]);
}

/// Bug caught: a post-marker `RemoteOutcomeUnknown` from the client is reported
/// without its `#unknown` row or claim.
#[test]
fn send_reporting_unknown_records_an_unknown_row() {
    let rig = write_rig(|scope, _| {
        let scope = scope.clone();
        Arc::new(move |_| {
            scope.begin_write(Channel::Resource).unwrap();
            Err(unknown(AuditState::IntentOnly))
        })
    });
    let err = rig.call_write().unwrap_err();
    assert!(same(&err, &unknown(AuditState::Recorded)), "{err:?}");
    assert_eq!(rig.rows(), vec![INTENT_ROW, UNKNOWN_ROW]);
}

// ----------------------------------------------------- write: not dispatched

/// Bug caught: a send that fails before the marker (including `PermitMismatch`)
/// is reported unknown, or leaves no closing row.
#[test]
fn pre_marker_send_failure_is_not_dispatched_with_a_closing_row() {
    let rig =
        write_rig(|_, _| Arc::new(|_| Err(not_dispatched(NotDispatchedReason::PermitMismatch))));
    let err = rig.call_write().unwrap_err();
    assert!(
        same(&err, &not_dispatched(NotDispatchedReason::PermitMismatch)),
        "{err:?}"
    );
    assert_eq!(rig.rows(), vec![INTENT_ROW, NOT_DISPATCHED_ROW]);
    assert_eq!(
        rig.scope.terminal(),
        Some(Outcome::NotDispatched(NotDispatchedReason::PermitMismatch))
    );
    assert!(!rig.scope.may_have_sent());
}

/// Bug caught: a prepare failure writes an intent row or takes a claim; it must
/// leave no row, no claim and the intent `NotStarted`. Untyped errors become
/// `ProbeFailed`, never `Transport` text.
#[test]
fn prepare_failure_leaves_no_row_and_no_claim() {
    for (scripted, want) in [
        (
            not_dispatched(NotDispatchedReason::TokenBudget),
            NotDispatchedReason::TokenBudget,
        ),
        (
            McpError::Transport("x".into()),
            NotDispatchedReason::ProbeFailed,
        ),
    ] {
        let rig = write_rig(|s, _| answer(s, false));
        *rig.fake.prepare_err.lock().unwrap() = Some(scripted);
        let err = rig.call_write().unwrap_err();
        assert!(same(&err, &not_dispatched(want)), "{err:?}");
        assert!(rig.rows().is_empty());
        assert_eq!(rig.scope.intent_state(), IntentState::NotStarted);
        assert_eq!(rig.scope.claim_stage(), ClaimStage::Open);
        assert_eq!(rig.sends(), 0);
    }
}

/// Bug caught: a scope cancelled during prepare still gets an intent row (and then
/// a closing row) although the waiter may already claim `NotDispatched`.
#[test]
fn cancel_before_the_intent_is_refused_without_rows() {
    let rig = write_rig(|s, _| answer(s, false));
    let scope = rig.scope.clone();
    *rig.fake.prepare_hook.lock().unwrap() = Some(Box::new(move || scope.cancel()));
    let err = rig.call_write().unwrap_err();
    assert!(
        same(&err, &not_dispatched(NotDispatchedReason::Cancelled)),
        "{err:?}"
    );
    assert!(rig.rows().is_empty());
    assert_eq!(rig.sends(), 0);
    assert_eq!(rig.scope.claim_stage(), ClaimStage::Open);
}

/// Bug caught: a failed intent append is tolerated (send proceeds) or leaves the
/// intent `Pending`; nothing may be sent and `arm_write` must stay refused.
#[test]
fn intent_append_failure_sends_nothing() {
    let rig = write_rig(|s, _| answer(s, false));
    drop_table(&rig.path);
    let err = rig.call_write().unwrap_err();
    assert!(
        same(&err, &not_dispatched(NotDispatchedReason::AuditUnavailable)),
        "{err:?}"
    );
    assert_eq!(rig.sends(), 0);
    assert_eq!(rig.scope.intent_state(), IntentState::Failed);
    assert_eq!(
        rig.scope.arm_write().unwrap_err(),
        ArmRefused::IntentNotCommitted
    );
    assert_eq!(rig.scope.claim_stage(), ClaimStage::Open);
}

/// Bug caught: a permit-less path to the wire. A scope cancelled before `begin_write`
/// inside send yields `NotDispatched(Cancelled)`, a closing row and a claimed
/// `NotDispatched` terminal (cancel racing `begin_write`: the scope mutex decides).
#[test]
fn cancel_racing_the_marker_is_not_dispatched_with_a_closing_row() {
    let rig = write_rig(|scope, _| {
        let scope = scope.clone();
        Arc::new(move |_| {
            scope.cancel();
            scope
                .begin_write(Channel::Resource)
                .map_err(|_| not_dispatched(NotDispatchedReason::Cancelled))?;
            Ok(response(false))
        })
    });
    let err = rig.call_write().unwrap_err();
    assert!(
        same(&err, &not_dispatched(NotDispatchedReason::Cancelled)),
        "{err:?}"
    );
    assert!(!rig.scope.may_have_sent());
    assert_eq!(rig.rows(), vec![INTENT_ROW, NOT_DISPATCHED_ROW]);
}

// ------------------------------------------------------ write: append failures

/// Bug caught: success is delivered although its row could not be written (D-23-9-36);
/// the reply must be unknown/`IntentOnly`, the fault signalled, the intent row alone left.
#[test]
fn outcome_row_failure_never_delivers_success() {
    let rig = write_rig(|scope, path| {
        let inner = answer(scope, false);
        let path = path.to_owned();
        Arc::new(move |p| {
            let r = inner(p);
            drop_table(&path);
            r
        })
    });
    let err = rig.call_write().unwrap_err();
    assert!(same(&err, &unknown(AuditState::IntentOnly)), "{err:?}");
    assert_eq!(rig.faults(), vec![WriteFault::OutcomeUnrecorded]);
    assert_eq!(rig.scope.terminal(), Some(Outcome::Returned));
}

/// Bug caught: a failed `#unknown` row is reported `Recorded`.
#[test]
fn unknown_row_failure_reports_intent_only() {
    let rig = write_rig(|scope, path| {
        let scope = scope.clone();
        let path = path.to_owned();
        Arc::new(move |_| {
            scope.begin_write(Channel::Resource).unwrap();
            drop_table(&path);
            Err(unknown(AuditState::IntentOnly))
        })
    });
    let err = rig.call_write().unwrap_err();
    assert!(same(&err, &unknown(AuditState::IntentOnly)), "{err:?}");
    assert_eq!(rig.faults(), vec![WriteFault::OutcomeUnrecorded]);
    assert_eq!(
        rig.scope.terminal(),
        Some(Outcome::Unknown(AuditState::IntentOnly))
    );
}

/// Bug caught: a failed closing `#not_dispatched` row is silent or changes the
/// (truthful) reply; it must quarantine via the `write-closing-unrecorded` fault.
#[test]
fn closing_row_failure_keeps_the_reply_and_signals_the_closing_fault() {
    let rig = write_rig(|_, path| {
        let path = path.to_owned();
        Arc::new(move |_| {
            drop_table(&path);
            Err(not_dispatched(NotDispatchedReason::ProbeFailed))
        })
    });
    let err = rig.call_write().unwrap_err();
    assert!(
        same(&err, &not_dispatched(NotDispatchedReason::ProbeFailed)),
        "{err:?}"
    );
    assert_eq!(rig.faults(), vec![WriteFault::ClosingUnrecorded]);
    assert_eq!(
        WriteFault::ClosingUnrecorded.stderr_line(),
        "write-closing-unrecorded"
    );
    assert_eq!(
        rig.scope.terminal(),
        Some(Outcome::NotDispatched(NotDispatchedReason::ProbeFailed))
    );
}

// ------------------------------------------------------------------ races

/// Bug caught: `NotDispatched` is claimed while the intent is `Pending` (the
/// append may still commit). With the worker blocked inside the intent append the
/// waiter's claim must be refused; when the worker resumes it records the intent,
/// then the closing row, with zero bytes sent.
#[test]
fn pending_intent_cannot_be_claimed_and_the_late_worker_closes_it() {
    let rig = write_rig(|s, _| answer(s, false));
    let lock = WriteLock::take(&rig.path);
    let adapter = Arc::clone(&rig.adapter);
    let (scope, ctx) = (rig.scope.clone(), rig.ctx.clone());
    let worker = std::thread::spawn(move || adapter.call_write(&scope, ctx, &extract));
    wait_until("intent pending", || {
        rig.scope.intent_state() == IntentState::Pending
    });

    // The waiter at the wall.
    rig.scope.cancel();
    assert!(rig.scope.claim(TerminalKind::NotDispatched).is_err());
    assert!(rig.scope.claim(TerminalKind::Unknown).is_err());
    assert_eq!(rig.scope.claim_stage(), ClaimStage::Open);

    lock.release();
    let err = worker.join().unwrap().unwrap_err();
    assert!(
        same(&err, &not_dispatched(NotDispatchedReason::Cancelled)),
        "{err:?}"
    );
    assert_eq!(rig.sends(), 0);
    assert_eq!(rig.rows(), vec![INTENT_ROW, NOT_DISPATCHED_ROW]);
}

/// Bug caught: both the waiter and the worker append a closing row. The waiter
/// claims `NotDispatched` while the worker is in `send` (marker clear); the loser
/// discards and exactly one `#not_dispatched` row results.
#[test]
fn waiter_first_not_dispatched_leaves_one_closing_row() {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let entered_tx = Mutex::new(entered_tx);
    let release_rx = Mutex::new(release_rx);
    let rig = write_rig(move |scope, _| {
        let scope = scope.clone();
        Arc::new(move |_| {
            entered_tx.lock().unwrap().send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
            scope
                .begin_write(Channel::Resource)
                .map_err(|_| not_dispatched(NotDispatchedReason::Cancelled))?;
            Ok(response(false))
        })
    });
    let adapter = Arc::clone(&rig.adapter);
    let (scope, ctx) = (rig.scope.clone(), rig.ctx.clone());
    let worker = std::thread::spawn(move || adapter.call_write(&scope, ctx, &extract));
    entered_rx.recv().unwrap();

    rig.scope.cancel();
    // Marker clear, intent committed: the waiter may claim NotDispatched, not Unknown.
    assert!(rig.scope.claim(TerminalKind::Unknown).is_err());
    let token = rig
        .scope
        .claim(TerminalKind::NotDispatched)
        .expect("waiter wins");
    release_tx.send(()).unwrap();
    let late = worker.join().unwrap().unwrap_err();
    assert!(matches!(late, McpError::NotDispatched(_)), "{late:?}");
    assert_eq!(rig.rows(), vec![INTENT_ROW], "the loser appends nothing");

    let audit = rig
        .adapter
        .record_not_dispatched(&rig.scope, &rig.ctx, &token, NotDispatchedReason::Cancelled)
        .unwrap();
    assert_eq!(audit, AuditState::Recorded);
    assert_eq!(rig.rows(), vec![INTENT_ROW, NOT_DISPATCHED_ROW]);
}

/// Bug caught: the worker delivers success after the waiter claimed `Unknown`
/// (marker set); the late worker must lose and the waiter's helper writes the one row.
#[test]
fn waiter_first_unknown_wins_over_a_late_answer() {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let entered_tx = Mutex::new(entered_tx);
    let release_rx = Mutex::new(release_rx);
    let rig = write_rig(move |scope, _| {
        let scope = scope.clone();
        Arc::new(move |_| {
            scope.begin_write(Channel::Resource).unwrap();
            entered_tx.lock().unwrap().send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
            Ok(response(false))
        })
    });
    let adapter = Arc::clone(&rig.adapter);
    let (scope, ctx) = (rig.scope.clone(), rig.ctx.clone());
    let worker = std::thread::spawn(move || adapter.call_write(&scope, ctx, &extract));
    entered_rx.recv().unwrap();

    rig.scope.cancel();
    assert!(
        rig.scope.claim(TerminalKind::NotDispatched).is_err(),
        "marker set"
    );
    let token = rig.scope.claim(TerminalKind::Unknown).expect("waiter wins");
    release_tx.send(()).unwrap();
    let late = worker.join().unwrap();
    assert!(late.is_err(), "no delivery after a lost claim");
    assert_eq!(rig.rows(), vec![INTENT_ROW]);

    let detail = rig
        .adapter
        .record_unknown(&rig.scope, &rig.ctx, &token)
        .unwrap();
    assert_eq!(detail.audit, AuditState::Recorded);
    assert_eq!(rig.rows(), vec![INTENT_ROW, UNKNOWN_ROW]);
    assert_eq!(
        rig.scope.terminal(),
        Some(Outcome::Unknown(AuditState::Recorded))
    );
}

/// Bug caught: a worker `Appending` claim is revocable. While its append is blocked
/// the waiter's `take_over` must be refused; the worker then finishes with one row.
#[test]
fn appending_claim_is_never_revoked() {
    let lock_cell: Arc<Mutex<Option<WriteLock>>> = Arc::new(Mutex::new(None));
    let cell = Arc::clone(&lock_cell);
    let rig = write_rig(move |scope, path| {
        let inner = answer(scope, false);
        let path = path.to_owned();
        Arc::new(move |p| {
            let r = inner(p);
            // Taken after the intent row: the outcome append will block.
            *cell.lock().unwrap() = Some(WriteLock::take(&path));
            r
        })
    });
    let adapter = Arc::clone(&rig.adapter);
    let (scope, ctx) = (rig.scope.clone(), rig.ctx.clone());
    let worker = std::thread::spawn(move || adapter.call_write(&scope, ctx, &extract));
    wait_until("worker appending", || {
        rig.scope.claim_stage() == ClaimStage::Appending
    });
    assert!(rig.scope.take_over().is_err());
    lock_cell.lock().unwrap().take().unwrap().release();
    assert!(worker.join().unwrap().is_ok());
    assert_eq!(rig.rows(), vec![INTENT_ROW, SUCCESS_ROW]);
}

/// Bug caught: after a takeover of a `Held` claim both claimants append (two
/// outcome rows). The stale token's helper fails at `begin_append`.
#[test]
fn takeover_of_a_held_claim_yields_one_outcome_row() {
    let rig = write_rig(|s, _| answer(s, false));
    // Drive the scope by hand to "sent, claim Held by a hung worker".
    rig.scope.begin_intent().unwrap();
    assert!(rig.adapter_intent_row());
    rig.scope.intent_committed();
    let _permit = rig.scope.arm_write().unwrap();
    rig.scope.begin_write(Channel::Resource).unwrap();
    rig.scope.cancel();
    let stale = rig.scope.claim(TerminalKind::Unknown).unwrap();
    let mine = rig.scope.take_over().unwrap();
    let detail = rig
        .adapter
        .record_unknown(&rig.scope, &rig.ctx, &mine)
        .unwrap();
    assert_eq!(detail.audit, AuditState::Recorded);
    assert!(rig
        .adapter
        .record_unknown(&rig.scope, &rig.ctx, &stale)
        .is_err());
    assert_eq!(rig.rows(), vec![INTENT_ROW, UNKNOWN_ROW]);
}

/// Bug caught: the waiter's closing append failure is swallowed; the reply stays
/// `NotDispatched` by contract, the lane fault fires, and the log reads unknown.
#[test]
fn waiter_closing_row_failure_signals_and_the_log_reads_unknown() {
    let rig = write_rig(|s, _| answer(s, false));
    rig.scope.begin_intent().unwrap();
    assert!(rig.adapter_intent_row());
    rig.scope.intent_committed();
    rig.scope.cancel();
    let token = rig.scope.claim(TerminalKind::NotDispatched).unwrap();
    drop_table(&rig.path);
    let audit = rig
        .adapter
        .record_not_dispatched(&rig.scope, &rig.ctx, &token, NotDispatchedReason::Cancelled)
        .unwrap();
    assert_eq!(audit, AuditState::IntentOnly);
    assert_eq!(rig.faults(), vec![WriteFault::ClosingUnrecorded]);
    assert_eq!(
        rig.scope.terminal(),
        Some(Outcome::NotDispatched(NotDispatchedReason::Cancelled))
    );
}

impl Rig {
    /// Appends the intent row the way `call_write` does, for hand-driven scopes.
    fn adapter_intent_row(&self) -> bool {
        self.tl
            .try_append_mcp_write_row(
                PID,
                None,
                self.scope.call_id().as_str(),
                INTENT_ROW,
                b"{}",
                maos_domain::invariants::i3::FrameOrigin::SpiritAuto,
            )
            .is_ok()
    }
}
