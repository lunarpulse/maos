//! Story 23-3 AC4 (D-23-3-04 A) — the consumer-level privacy witness.
//!
//! A REAL Transparency Log file carries a secret-shaped string, an e-mail address and a marker
//! sentence in the prompt (kind 9), in the tool arguments (kind 18) and, with a planted
//! principal, attribution and `task_ref`, in a cost frame (kind 29). The rows run through the
//! real `IacAuditSource`, the `Projector` and the real `OtlpHttpSpanExporter` over a recording
//! `IoSubsystemPort`; every byte the port received (URL, header names and values, body) is
//! scanned. The bearer is the one credential the collector legitimately receives, in exactly
//! one place: the `Authorization` header. It must appear nowhere else.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use maos_domain::cost::{
    AttributionConfidence, AttributionSource, CostAttributionPayload, CostDimension, CostFrameBody,
    PrincipalRef,
};
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_iac::{FrameFilter, FrameKind, TransparencyLogAdapter};
use maos_telemetry::durable_projection::iac_source::IacAuditSource;
use maos_telemetry::durable_projection::{CursorStore, JournalEvent, Limits, Projector};
use maos_telemetry::{ulid_string, OtlpHttpConfig, OtlpHttpSpanExporter};

const SECRET: &str = "sk-live-PLANTEDSECRET0123";
const EMAIL: &str = "victim.person@example.com";
const MARKER: &str = "ZEBRA-MARKER-SENTENCE";
const PRINCIPAL: &str = "principal-planted-9f3c";
const TASK_REF: &str = "workflow:planted-task-ref";
const BEARER: &str = "planted-bearer-TOKEN-7d41";

const TOKENS_IN: i64 = 4242;
const TOKENS_OUT: i64 = 777;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("maos-otlp-privacy-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone)]
struct Received {
    url: String,
    body: Vec<u8>,
    headers: Vec<(String, String)>,
}

/// Records every request; never answers with anything but an empty success.
struct RecordingIo {
    requests: Mutex<Vec<Received>>,
}

impl IoSubsystemPort for RecordingIo {
    fn http_get(&self, _url: &str) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("unused".into()))
    }
    fn http_post(&self, _u: &str, _b: &[u8], _h: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("unused".into()))
    }
    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        _response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.requests.lock().unwrap().push(Received {
            url: url.into(),
            body: body.to_vec(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        });
        Ok(HttpExchange {
            status: 200,
            body: b"{}".to_vec(),
            header: None,
        })
    }
    fn never_follows_redirects(&self) -> bool {
        true
    }
}

fn tid(n: u8) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0] = 0x01;
    b[15] = n;
    b
}

fn insert(
    log: &TransparencyLogAdapter,
    kind: FrameKind,
    pid: u32,
    corr: &str,
    intent: &str,
    payload: &[u8],
) {
    let _ = log.insert_frame_event_with_correlation(
        kind,
        pid,
        None,
        corr,
        intent,
        payload,
        FrameOrigin::Kernel,
    );
}

fn accept_row(log: &TransparencyLogAdapter, pid: u32, task: u8) {
    let id = ulid_string(&tid(task));
    insert(
        log,
        FrameKind::TelemetryEvent,
        pid,
        &format!("maos.task/{id}"),
        &format!("task.{id}:accepted"),
        br#"{"spirit_id":"spirit-a"}"#,
    );
}

fn terminal_row(log: &TransparencyLogAdapter, pid: u32, task: u8) {
    let id = ulid_string(&tid(task));
    insert(
        log,
        FrameKind::TelemetryEvent,
        pid,
        &format!("maos.task/{id}"),
        &format!("task.{id}:failed"),
        br#"{"state":"failed"}"#,
    );
}

/// The kind-29 payload: the token counts the spans must carry, plus a planted principal,
/// attribution and `task_ref` that must not.
fn planted_cost_payload(pid: u32) -> Vec<u8> {
    let mut dimensions = BTreeMap::new();
    dimensions.insert(CostDimension::TokensIn, TOKENS_IN);
    dimensions.insert(CostDimension::TokensOut, TOKENS_OUT);
    serde_json::to_vec(&CostFrameBody {
        payload: CostAttributionPayload {
            schema_version: 2,
            timestamp_ns: 1,
            spirit_pid: pid,
            provider: "openai".into(),
            model: "gpt-test".into(),
            principal: PrincipalRef::Resolved {
                principal_id: PRINCIPAL.into(),
            },
            attribution_source: AttributionSource::SessionPrincipal,
            attribution_confidence: AttributionConfidence::Exact,
            dimensions,
        },
        task_ref: Some(TASK_REF.into()),
    })
    .unwrap()
}

/// Every planted string, in the prompt and in the tool arguments.
fn planted_content() -> String {
    format!("{MARKER} {EMAIL} {SECRET} {PRINCIPAL} {TASK_REF} {BEARER}")
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn operation_name_attr(operation: &str) -> String {
    format!("{{\"key\":\"gen_ai.operation.name\",\"value\":{{\"stringValue\":\"{operation}\"}}}}")
}

#[test]
fn planted_content_never_reaches_a_byte_the_collector_received() {
    let dir = TempDir::new();
    let db = dir.path().join("audit.sqlite");
    let log = Arc::new(TransparencyLogAdapter::open(&db, 1).unwrap());
    let pid = 7;
    let task = 1;

    accept_row(&log, pid, task);
    insert(
        &log,
        FrameKind::InferenceCall,
        pid,
        "c",
        "infer:default->openai:gpt-test",
        format!("prompt: {}", planted_content()).as_bytes(),
    );
    insert(
        &log,
        FrameKind::CostAttribution,
        pid,
        "c",
        "cost",
        &planted_cost_payload(pid),
    );
    insert(
        &log,
        FrameKind::McpInvocation,
        pid,
        "c",
        "mcp:files/read",
        format!("{{\"path\":\"{}\"}}", planted_content()).as_bytes(),
    );
    terminal_row(&log, pid, task);

    // The plant is real: the stored prompt and tool arguments hold the marker sentence, so the
    // absence below is the projection's doing, not an empty fixture.
    let stored = log
        .query_frames(FrameFilter {
            order_by_insertion: true,
            ..FrameFilter::default()
        })
        .unwrap();
    for kind in [FrameKind::InferenceCall, FrameKind::McpInvocation] {
        let row = stored.iter().find(|e| e.kind == kind).expect("stored row");
        assert!(
            String::from_utf8_lossy(&row.payload_redacted).contains(MARKER),
            "the marker sentence must be in the stored payload of {kind:?}"
        );
    }

    // Real source -> projector -> projection.
    let source = IacAuditSource::new(Arc::clone(&log), Arc::new(|_| None));
    let journal: RefCell<Vec<JournalEvent>> = RefCell::default();
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.borrow_mut().push(event.clone());
        Ok(())
    };
    let store = CursorStore::at(db.with_file_name("cursor"), "https://collector.example");
    let mut projector = Projector::open(store, &source, Limits::default(), &sink, 1).unwrap();
    let poll = projector.poll(&source, &sink, now()).unwrap();
    assert_eq!(poll.batches.len(), 1);
    let projection = poll.batches[0].project().unwrap();
    assert_eq!(projection.traces.len(), 1);
    assert_eq!(projection.traces[0].spans.len(), 3);

    // Real exporter, planted bearer, recording port.
    let io = Arc::new(RecordingIo {
        requests: Mutex::new(Vec::new()),
    });
    let config = OtlpHttpConfig::new("http://127.0.0.1:4318/", "maos", "host-1")
        .unwrap()
        .with_bearer(BEARER)
        .unwrap();
    let exporter =
        OtlpHttpSpanExporter::new(maos_domain::outbound::fixture::policed(io.clone()), config);
    let mut exported = 0;
    for trace in &projection.traces {
        exported += exporter.export_projected(&trace.spans).unwrap();
    }
    assert_eq!(exported, 3);

    let requests = io.requests.lock().unwrap().clone();
    assert!(!requests.is_empty());

    // Positive control: the three spans and the exact token counts arrived, so an empty or
    // wrong-shaped request cannot satisfy the scan below.
    let bodies: Vec<String> = requests
        .iter()
        .map(|r| String::from_utf8(r.body.clone()).unwrap())
        .collect();
    let all_bodies = bodies.join("\n");
    for operation in ["invoke_agent", "chat", "execute_tool"] {
        assert!(
            all_bodies.contains(&operation_name_attr(operation)),
            "the {operation} span must have arrived: {all_bodies}"
        );
    }
    assert!(all_bodies.contains(&format!(
        "{{\"key\":\"gen_ai.usage.input_tokens\",\"value\":{{\"intValue\":\"{TOKENS_IN}\"}}}}"
    )));
    assert!(all_bodies.contains(&format!(
        "{{\"key\":\"gen_ai.usage.output_tokens\",\"value\":{{\"intValue\":\"{TOKENS_OUT}\"}}}}"
    )));

    // The bearer reaches the collector in exactly one place.
    let authorization = format!("Bearer {BEARER}");
    for request in &requests {
        let carriers: Vec<_> = request
            .headers
            .iter()
            .filter(|(k, v)| k.contains(BEARER) || v.contains(BEARER))
            .collect();
        assert_eq!(
            carriers,
            [&("Authorization".to_string(), authorization.clone())],
            "the bearer may only travel as the Authorization header value"
        );
    }

    // The scan: every byte received, URL, header names and values, body.
    let planted = [SECRET, EMAIL, MARKER, PRINCIPAL, TASK_REF, BEARER];
    for request in &requests {
        let mut received = Vec::new();
        received.extend_from_slice(request.url.as_bytes());
        for (name, value) in &request.headers {
            received.extend_from_slice(name.as_bytes());
            // The Authorization value is the single sanctioned carrier of the bearer (checked
            // above); every other header value is scanned whole.
            if !(name == "Authorization" && *value == authorization) {
                received.extend_from_slice(value.as_bytes());
            }
        }
        received.extend_from_slice(&request.body);
        let received = String::from_utf8_lossy(&received);
        for needle in planted {
            assert!(!received.contains(needle), "leaked {needle}");
        }
    }
    assert!(journal.borrow().is_empty());
}

/// A halt raise row whose non-exported fields hold a secret-shaped string, an e-mail address,
/// a marker sentence, a principal and a task reference: the span carries the halt facts only.
#[test]
fn planted_content_in_a_halt_row_never_reaches_a_byte_the_collector_received() {
    let dir = TempDir::new();
    let db = dir.path().join("audit.sqlite");
    let log = Arc::new(TransparencyLogAdapter::open(&db, 1).unwrap());
    let pid = 7;

    accept_row(&log, pid, 1);
    let raise = serde_json::json!({
        "halt_id": "01HPRIVACYHALT",
        "tag": "claim.vulnerability",
        "value": 0.75,
        "threshold": 0.5,
        "policy_id": "on_value_above",
        "derived_from": format!("{SECRET} {EMAIL} {MARKER}"),
        "spirit_id": format!("{PRINCIPAL} {TASK_REF}"),
        "to_pid": 9,
    });
    // A raise as the kernel writes it (`halt/mod.rs`): no correlation id, origin `SpiritAuto`,
    // the Spirit's tag as the intent. A kind-3 row WITH a correlation id is a carry row.
    let _ = log.insert_frame_event(
        FrameKind::EpistemicHalt,
        pid,
        None,
        "claim.vulnerability",
        raise.to_string().as_bytes(),
        FrameOrigin::SpiritAuto,
    );
    terminal_row(&log, pid, 1);

    // The plant is real: the stored halt payload holds the marker sentence.
    let stored = log
        .query_frames(FrameFilter {
            order_by_insertion: true,
            ..FrameFilter::default()
        })
        .unwrap();
    let halt_row = stored
        .iter()
        .find(|e| e.kind == FrameKind::EpistemicHalt)
        .expect("stored halt row");
    assert!(String::from_utf8_lossy(&halt_row.payload_redacted).contains(MARKER));

    let source = IacAuditSource::new(Arc::clone(&log), Arc::new(|_| None));
    let sink = |_: &JournalEvent| -> Result<(), String> { Ok(()) };
    let store = CursorStore::at(db.with_file_name("cursor"), "https://collector.example");
    let mut projector = Projector::open(store, &source, Limits::default(), &sink, 1).unwrap();
    let poll = projector.poll(&source, &sink, now()).unwrap();
    assert_eq!(poll.batches.len(), 1);
    let projection = poll.batches[0].project().unwrap();
    assert_eq!(
        projection.traces[0].spans.len(),
        2,
        "invoke_agent and maos.halt"
    );

    let io = Arc::new(RecordingIo {
        requests: Mutex::new(Vec::new()),
    });
    let config = OtlpHttpConfig::new("http://127.0.0.1:4318/", "maos", "host-1").unwrap();
    let exporter =
        OtlpHttpSpanExporter::new(maos_domain::outbound::fixture::policed(io.clone()), config);
    for trace in &projection.traces {
        assert_eq!(exporter.export_projected(&trace.spans).unwrap(), 2);
    }

    let requests = io.requests.lock().unwrap().clone();
    assert!(!requests.is_empty());
    let bodies: Vec<String> = requests
        .iter()
        .map(|r| String::from_utf8(r.body.clone()).unwrap())
        .collect();
    let all_bodies = bodies.join("\n");
    // Positive control: the halt span and its facts arrived.
    for (key, value) in [
        ("maos.halt_id", "01HPRIVACYHALT"),
        ("maos.tag", "claim.vulnerability"),
        ("maos.predicate_kind", "on_value_above"),
        ("maos.threshold", "0.5"),
        ("maos.value_band", "over"),
    ] {
        assert!(
            all_bodies.contains(&format!(
                "{{\"key\":\"{key}\",\"value\":{{\"stringValue\":\"{value}\"}}}}"
            )),
            "{key} must have arrived: {all_bodies}"
        );
    }
    assert!(all_bodies.contains("\"name\":\"maos.halt\""));

    // The scan: every byte received, including the raw value and the carry-shaped fields.
    let planted = [
        SECRET,
        EMAIL,
        MARKER,
        PRINCIPAL,
        TASK_REF,
        "0.75",
        "to_pid",
        "derived_from",
    ];
    for request in &requests {
        let mut received = Vec::new();
        received.extend_from_slice(request.url.as_bytes());
        for (name, value) in &request.headers {
            received.extend_from_slice(name.as_bytes());
            received.extend_from_slice(value.as_bytes());
        }
        received.extend_from_slice(&request.body);
        let received = String::from_utf8_lossy(&received);
        for needle in planted {
            assert!(!received.contains(needle), "leaked {needle}");
        }
    }
}
