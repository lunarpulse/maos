//! Story 23-3 D-23-3-06/08 — the OTLP/HTTP JSON exporter over an injected `IoSubsystemPort`.
//! Hermetic: a recording fake port, no sockets.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use maos_domain::outbound::OutboundRefusal;
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_domain::ports::trace_sink::{IacFrameSpanAttrs, TraceSink};
use maos_telemetry::{
    AttrValue, OtelTraceSink, OtelTraceSinkConfig, OtlpConfigError, OtlpExportError,
    OtlpHttpConfig, OtlpHttpSpanExporter, ProjectedSpan, SpanKind,
};
use opentelemetry::trace::{
    SpanContext, SpanId, SpanKind as OtelKind, Status, TraceFlags, TraceId, TraceState,
};
use opentelemetry::{InstrumentationScope, KeyValue};
use opentelemetry_sdk::trace::{SpanData, SpanEvents, SpanExporter, SpanLinks};

const SECRET: &str = "bearer-secret-XYZ-123";

#[derive(Debug, Clone)]
struct Req {
    url: String,
    body: String,
    headers: Vec<(String, String)>,
}

struct FakeIo {
    replies: Mutex<VecDeque<Result<HttpExchange, IoError>>>,
    requests: Mutex<Vec<Req>>,
    no_follow: bool,
}

impl FakeIo {
    fn new(replies: Vec<Result<HttpExchange, IoError>>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            requests: Mutex::new(Vec::new()),
            no_follow: true,
        })
    }
    fn requests(&self) -> Vec<Req> {
        self.requests.lock().unwrap().clone()
    }
}

impl IoSubsystemPort for FakeIo {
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
        self.requests.lock().unwrap().push(Req {
            url: url.into(),
            body: String::from_utf8(body.to_vec()).unwrap(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        });
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(ok("{}")))
    }
    fn never_follows_redirects(&self) -> bool {
        self.no_follow
    }
}

fn ok(body: &str) -> HttpExchange {
    status(200, body)
}

fn status(status: u16, body: &str) -> HttpExchange {
    HttpExchange {
        status,
        body: body.as_bytes().to_vec(),
        header: None,
    }
}

fn exporter(io: &Arc<FakeIo>) -> OtlpHttpSpanExporter {
    let cfg = OtlpHttpConfig::new("http://127.0.0.1:4318/", "maos", "host-1")
        .unwrap()
        .with_bearer(SECRET)
        .unwrap();
    OtlpHttpSpanExporter::new(io.clone(), cfg).unwrap()
}

fn projected(n: u8) -> ProjectedSpan {
    ProjectedSpan {
        trace_id: [1; 16],
        span_id: [n; 8],
        parent_span_id: Some([9; 8]),
        name: "chat model-x".into(),
        kind: SpanKind::Client,
        start_ns: 1_700_000_000_000_000_001,
        end_ns: 1_700_000_000_000_000_001,
        attributes: vec![
            ("gen_ai.operation.name", AttrValue::Str("chat".into())),
            ("gen_ai.usage.input_tokens", AttrValue::Int(42)),
            ("error.type", AttrValue::Str("rate_limited".into())),
            // not on the allow-list: must never reach the wire
            (
                "gen_ai.input.messages",
                AttrValue::Str("PROMPT-MARKER".into()),
            ),
        ],
    }
}

fn live_span(name: &'static str, attrs: Vec<KeyValue>) -> SpanData {
    SpanData {
        span_context: SpanContext::new(
            TraceId::from_bytes([2; 16]),
            SpanId::from_bytes([3; 8]),
            TraceFlags::SAMPLED,
            false,
            TraceState::default(),
        ),
        parent_span_id: SpanId::INVALID,
        parent_span_is_remote: false,
        span_kind: OtelKind::Internal,
        name: Cow::Borrowed(name),
        start_time: UNIX_EPOCH + Duration::from_nanos(5),
        end_time: UNIX_EPOCH + Duration::from_nanos(9),
        attributes: attrs,
        dropped_attributes_count: 0,
        events: SpanEvents::default(),
        links: SpanLinks::default(),
        status: Status::Unset,
        instrumentation_scope: InstrumentationScope::builder("maos-telemetry")
            .with_version("0.1.0")
            .build(),
    }
}

#[test]
fn projected_span_wire_shape_is_exact() {
    let io = FakeIo::new(vec![Ok(ok("{}"))]);
    let ex = exporter(&io);
    assert_eq!(ex.export_projected(&[projected(7)]), Ok(1));

    let reqs = io.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, "http://127.0.0.1:4318/v1/traces");
    assert!(reqs[0]
        .headers
        .contains(&("Content-Type".into(), "application/json".into())));
    assert!(reqs[0]
        .headers
        .contains(&("Authorization".into(), format!("Bearer {SECRET}"))));

    let version = env!("CARGO_PKG_VERSION");
    let expected = format!(
        concat!(
            "{{\"resourceSpans\":[{{\"resource\":{{\"attributes\":[",
            "{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"maos\"}}}},",
            "{{\"key\":\"service.instance.id\",\"value\":{{\"stringValue\":\"host-1\"}}}}]}},",
            "\"scopeSpans\":[{{\"scope\":{{\"name\":\"maos-telemetry\",\"version\":\"{v}\",",
            "\"attributes\":[{{\"key\":\"maos.semconv.genai\",\"value\":{{\"stringValue\":\"0.1.0\"}}}}]}},",
            "\"spans\":[{{\"traceId\":\"01010101010101010101010101010101\",",
            "\"spanId\":\"0707070707070707\",\"parentSpanId\":\"0909090909090909\",",
            "\"name\":\"chat model-x\",\"kind\":3,",
            "\"startTimeUnixNano\":\"1700000000000000001\",\"endTimeUnixNano\":\"1700000000000000001\",",
            "\"attributes\":[{{\"key\":\"gen_ai.operation.name\",\"value\":{{\"stringValue\":\"chat\"}}}},",
            "{{\"key\":\"gen_ai.usage.input_tokens\",\"value\":{{\"intValue\":\"42\"}}}},",
            "{{\"key\":\"error.type\",\"value\":{{\"stringValue\":\"rate_limited\"}}}}],",
            "\"status\":{{\"code\":2}}}}]}}]}}]}}"
        ),
        v = version
    );
    assert_eq!(reqs[0].body, expected);
    assert!(!reqs[0].body.contains("PROMPT-MARKER"));
    let stats = ex.stats();
    assert_eq!(
        (
            stats.exported_spans,
            stats.filtered_attrs,
            stats.export_errors
        ),
        (1, 1, 0)
    );
}

#[test]
fn acknowledgement_rules_and_error_counting() {
    let cases: Vec<(Result<HttpExchange, IoError>, OtlpExportError)> = vec![
        (
            Ok(status(301, "SECRET-RESPONSE-BODY")),
            OtlpExportError::Redirect(Some(301)),
        ),
        (Ok(status(307, "")), OtlpExportError::Redirect(Some(307))),
        (
            Ok(status(500, "SECRET-RESPONSE-BODY")),
            OtlpExportError::HttpStatus(500),
        ),
        (Ok(status(401, "")), OtlpExportError::HttpStatus(401)),
        (Ok(status(204, "")), OtlpExportError::MalformedAck),
        (
            Ok(ok("SECRET-RESPONSE-BODY")),
            OtlpExportError::MalformedAck,
        ),
        (Ok(ok("[]")), OtlpExportError::MalformedAck),
        (
            Err(IoError::Transport("SECRET-TRANSPORT-TEXT".into())),
            OtlpExportError::Transport,
        ),
    ];
    for (reply, want) in cases {
        let io = FakeIo::new(vec![reply]);
        let ex = exporter(&io);
        let err = ex.export_projected(&[projected(1)]).unwrap_err();
        assert_eq!(err, want);
        let rendered = format!("{err} {err:?} {ex:?} {:?}", ex.stats());
        assert!(!rendered.contains("SECRET"), "{rendered}");
        assert!(!rendered.contains(SECRET), "{rendered}");
        let s = ex.stats();
        assert_eq!(
            (s.export_errors, s.exported_spans, s.failed_spans),
            (1, 0, 1)
        );
        assert_eq!(io.requests().len(), 1, "never retried or followed");
    }
    // 2xx range and a warning-only partial success (rejected 0) are acknowledgements.
    let io = FakeIo::new(vec![
        Ok(status(202, "{}")),
        Ok(ok(
            "{\"partialSuccess\":{\"rejectedSpans\":\"0\",\"errorMessage\":\"SECRET-WARN\"}}",
        )),
        Ok(ok(
            "{\"partialSuccess\":{\"rejectedSpans\":\"1\",\"errorMessage\":\"SECRET-WARN\"}}",
        )),
    ]);
    let ex = exporter(&io);
    assert_eq!(ex.export_projected(&[projected(1)]), Ok(1));
    assert_eq!(ex.export_projected(&[projected(2)]), Ok(1));
    // Rejected spans are a distinct, non-retryable outcome: never `Ok`, never re-sent here.
    let err = ex.export_projected(&[projected(3)]).unwrap_err();
    assert_eq!(err, OtlpExportError::PartialRejection { rejected: 1 });
    assert!(!err.retryable());
    assert!(!format!("{err} {err:?}").contains("SECRET"));
    assert_eq!(io.requests().len(), 3);
    let s = ex.stats();
    assert_eq!(
        (s.rejected_spans, s.exported_spans, s.export_errors),
        (1, 2, 0)
    );
    assert!(OtlpExportError::Transport.retryable());
    assert!(OtlpExportError::HttpStatus(503).retryable());
    assert!(!OtlpExportError::HttpStatus(400).retryable());
}

/// A 2xx whose body the transport could not read (over its size bound, or a read failure)
/// came from a collector that accepted the request. Mapping it to a retryable `Transport`
/// re-sent the batch for ever; it is a malformed acknowledgement, parked `ack_malformed`.
/// Every other `IoError` stays what it was. Fails for that bug: `Decode` -> `Transport`.
#[test]
fn an_unreadable_success_body_is_a_malformed_ack_and_other_io_errors_stay_transport() {
    let cases: Vec<(IoError, OtlpExportError, bool)> = vec![
        (
            IoError::Decode("SECRET-BODY-TEXT".into()),
            OtlpExportError::MalformedAck,
            false,
        ),
        (
            IoError::InvalidUrl("SECRET-URL-TEXT".into()),
            OtlpExportError::Transport,
            true,
        ),
        (
            IoError::Transport("SECRET-TRANSPORT-TEXT".into()),
            OtlpExportError::Transport,
            true,
        ),
    ];
    for (error, want, retryable) in cases {
        let io = FakeIo::new(vec![Err(error)]);
        let ex = exporter(&io);
        let err = ex.export_projected(&[projected(1)]).unwrap_err();
        assert_eq!(err, want);
        assert_eq!(err.retryable(), retryable, "{err:?}");
        assert_eq!(
            err.park_reason(),
            (!retryable).then_some("ack_malformed"),
            "{err:?}"
        );
        assert!(!format!("{err} {err:?} {ex:?}").contains("SECRET"));
        assert_eq!(ex.stats().malformed_acks, u64::from(!retryable));
    }
}

/// A failed status whose body the transport could not read comes back as an exchange with
/// the status and what was read (here nothing). It is classified by status: a 503 is held
/// and retried, never parked. Fails for the bug: the exporter parking such an answer
/// (`MalformedAck`) because the body is empty or short.
#[test]
fn an_unreadable_failed_status_body_is_classified_by_its_status_and_retried() {
    for code in [429_u16, 502, 503, 504] {
        let io = FakeIo::new(vec![Ok(status(code, ""))]);
        let ex = exporter(&io);
        let err = ex.export_projected(&[projected(1)]).unwrap_err();
        assert_eq!(err, OtlpExportError::HttpStatus(code));
        assert!(err.retryable(), "{code}");
    }
}

/// 405, 406, 411 and 415 describe the deployment (a wrong path, a receiver that does not
/// take JSON), like 401, 403 and 404: held, never parked batch by batch.
#[test]
fn deployment_statuses_are_held_together() {
    for status in [401_u16, 403, 404, 405, 406, 408, 411, 415] {
        let error = OtlpExportError::HttpStatus(status);
        assert!(error.retryable(), "{status} must be held");
        assert_eq!(error.park_reason(), None, "{status}");
    }
    for status in [400_u16, 410, 413, 422] {
        let error = OtlpExportError::HttpStatus(status);
        assert!(!error.retryable(), "{status} is a batch refusal");
        assert!(error.park_reason().is_some(), "{status}");
    }
}

#[test]
fn config_and_port_contracts() {
    for bad in [
        "ftp://x",
        "http://",
        "http://user:pw@host",
        "http://h/p?q=1",
        "http://h/p#f",
        "http://h /p",
        "localhost:4318",
    ] {
        assert_eq!(
            OtlpHttpConfig::new(bad, "maos", "h").unwrap_err(),
            OtlpConfigError::InvalidEndpoint,
            "{bad}"
        );
    }
    let cfg = OtlpHttpConfig::new("https://c.example/otel", "maos", "h").unwrap();
    assert_eq!(cfg.traces_url(), "https://c.example/otel/v1/traces");
    assert_eq!(
        cfg.clone().with_bearer("a b").unwrap_err(),
        OtlpConfigError::InvalidBearer
    );
    assert_eq!(
        cfg.clone().with_bearer("a\r\nX: y").unwrap_err(),
        OtlpConfigError::InvalidBearer
    );
    let shown = format!("{:?}", cfg.with_bearer(SECRET).unwrap());
    assert!(!shown.contains(SECRET));

    let mut io = FakeIo::new(vec![]);
    Arc::get_mut(&mut io).unwrap().no_follow = false;
    let cfg = OtlpHttpConfig::new("http://127.0.0.1:1", "maos", "h").unwrap();
    assert_eq!(
        OtlpHttpSpanExporter::new(io, cfg).unwrap_err(),
        OtlpConfigError::RedirectContractMissing
    );
}

#[test]
fn large_batches_are_split_per_request() {
    let io = FakeIo::new(vec![]);
    let ex = exporter(&io);
    let spans: Vec<_> = (1..=300u32)
        .map(|n| {
            let mut s = projected(1);
            s.span_id = u64::from(n).to_be_bytes();
            s
        })
        .collect();
    assert_eq!(ex.export_projected(&spans), Ok(300));
    let reqs = io.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        reqs.iter()
            .map(|r| r.body.matches("\"traceId\"").count())
            .sum::<usize>(),
        300
    );
}

#[test]
fn live_spans_use_closed_allow_list() {
    let io = FakeIo::new(vec![]);
    let ex = exporter(&io);
    let frame = "ab".repeat(16);
    let good = live_span(
        "maos.iac_frame",
        vec![
            KeyValue::new("service.name", "maos"),
            KeyValue::new("otel.scope.name", "maos-telemetry"),
            KeyValue::new("maos.frame_id", frame.clone()),
            KeyValue::new("maos.frame_kind", "Inference"),
            KeyValue::new("maos.intent", "my secret sentence with spaces"),
            KeyValue::new("gen_ai.input.messages", "PROMPT-MARKER"),
            KeyValue::new("principal", "alice@example.com"),
        ],
    );
    let unknown = live_span("custom.span", vec![KeyValue::new("x", "PROMPT-MARKER")]);
    let mut bad_ids = live_span("maos.halt", vec![]);
    bad_ids.span_context = SpanContext::empty_context();

    let result = futures::executor::block_on(ex.export(vec![good, unknown, bad_ids]));
    assert!(result.is_ok());

    let body = &io.requests()[0].body;
    assert!(body.contains("\"name\":\"maos.iac_frame\""));
    assert!(body.contains(&format!("\"traceId\":\"{}\"", "02".repeat(16))));
    assert!(body.contains("\"startTimeUnixNano\":\"5\""));
    assert!(body.contains(&frame));
    assert!(body.contains("Inference"));
    for leaked in [
        "PROMPT-MARKER",
        "alice@example.com",
        "secret sentence",
        "custom.span",
        "maos.halt",
    ] {
        assert!(!body.contains(leaked), "{leaked} leaked: {body}");
    }
    let s = ex.stats();
    assert_eq!(s.exported_spans, 1);
    assert_eq!(s.filtered_spans, 2);
    assert_eq!(s.filtered_attrs, 3); // intent, messages, principal
}

#[tokio::test(flavor = "multi_thread")]
async fn sdk_worker_exports_through_the_port_and_counts_errors() {
    let io = FakeIo::new(vec![Ok(ok("{}")), Ok(status(503, "SECRET-RESPONSE-BODY"))]);
    let ex = exporter(&io);
    let (sink, probe) =
        OtelTraceSink::with_bounded_channel(ex.clone(), OtelTraceSinkConfig::default(), 8);

    drop(sink.iac_frame_span(IacFrameSpanAttrs {
        frame_id: [0xab; 16],
        kind: "Inference",
        intent: "infer",
    }));
    tokio::time::timeout(Duration::from_secs(30), probe.wait_until_exported(1))
        .await
        .expect("first export acknowledged");
    assert_eq!(ex.stats().exported_spans, 1);
    let body = &io.requests()[0].body;
    assert!(body.contains("\"name\":\"maos.iac_frame\""));
    assert!(body.contains(&"ab".repeat(16)));

    drop(sink.iac_frame_span(IacFrameSpanAttrs {
        frame_id: [0xcd; 16],
        kind: "Inference",
        intent: "infer",
    }));
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while probe.last_export_error().is_none() {
        assert!(std::time::Instant::now() < deadline, "error never recorded");
        tokio::task::yield_now().await;
    }
    let msg = probe.last_export_error().unwrap();
    assert!(msg.contains("otlp_http_status") && !msg.contains("SECRET"));
    assert_eq!(ex.stats().export_errors, 1);
    assert!(probe.worker_running());
}

fn spans_with_distinct_ids(count: u32) -> Vec<ProjectedSpan> {
    (1..=count)
        .map(|n| {
            let mut s = projected(1);
            s.span_id = u64::from(n).to_be_bytes();
            s
        })
        .collect()
}

#[test]
fn a_partial_rejection_followed_by_a_transport_failure_is_parked_and_never_resent() {
    // 300 spans = two requests: chunk 1 answers a partial rejection, chunk 2 fails in transport.
    let io = FakeIo::new(vec![
        Ok(ok("{\"partialSuccess\":{\"rejectedSpans\":\"3\"}}")),
        Err(IoError::Transport("connection reset".into())),
    ]);
    let ex = exporter(&io);
    let spans = spans_with_distinct_ids(300);
    assert_eq!(
        ex.export_projected(&spans),
        Err(OtlpExportError::PartialRejection { rejected: 3 })
    );
    let reqs = io.requests();
    assert_eq!(reqs.len(), 2, "the later chunk is still attempted once");
    assert_eq!(
        reqs.iter()
            .filter(|r| r.body.contains("\"spanId\":\"0000000000000001\""))
            .count(),
        1,
        "the chunk the collector answered is sent exactly once"
    );
    let err = OtlpExportError::PartialRejection { rejected: 3 };
    assert!(!err.retryable());
    assert_eq!(err.park_reason(), None);

    // Without a partial rejection a later transport failure stays a retryable transport error.
    let io = FakeIo::new(vec![
        Ok(ok("{}")),
        Err(IoError::Transport("connection reset".into())),
    ]);
    assert_eq!(
        exporter(&io).export_projected(&spans),
        Err(OtlpExportError::Transport)
    );

    // All chunks acknowledged: unchanged.
    let io = FakeIo::new(vec![Ok(ok("{}")), Ok(ok("{}"))]);
    assert_eq!(exporter(&io).export_projected(&spans), Ok(300));
    assert_eq!(io.requests().len(), 2);
}

#[test]
fn a_redirect_answer_from_the_policed_transport_is_refused_not_retried() {
    // The policed transport refuses a 3xx exchange as `outbound_redirect_refused` (no status);
    // an inner port that folds statuses reports `status 3XX`.
    for (reply, expected) in [
        (
            OutboundRefusal::Redirect.code().to_owned(),
            OtlpExportError::Redirect(None),
        ),
        (
            "status 302".to_owned(),
            OtlpExportError::Redirect(Some(302)),
        ),
    ] {
        let io = FakeIo::new(vec![Err(IoError::Transport(reply))]);
        let ex = exporter(&io);
        let err = ex.export_projected(&[projected(1)]).unwrap_err();
        assert_eq!(err, expected);
        assert!(!err.retryable());
        assert_eq!(err.park_reason(), Some("redirect_refused"));
        let stats = ex.stats();
        assert_eq!(stats.redirects_refused, 1);
        assert_eq!(stats.export_errors, 1);
    }

    // The exporter's text is the outbound policy's refusal code, not a copy that can drift.
    assert_eq!(
        OutboundRefusal::Redirect.code(),
        "outbound_redirect_refused"
    );

    // A plain transport error and a non-redirect status text stay Transport.
    for reply in [
        IoError::Transport("connection reset".into()),
        IoError::Transport("status 500".into()),
        IoError::Transport("status 3".into()),
        IoError::Transport("status 3021".into()),
    ] {
        let io = FakeIo::new(vec![Err(reply)]);
        let ex = exporter(&io);
        assert_eq!(
            ex.export_projected(&[projected(1)]),
            Err(OtlpExportError::Transport)
        );
        assert_eq!(ex.stats().redirects_refused, 0);
    }

    // A body the transport could not read is not a redirect whatever its text says: it is an
    // answer that is not an acknowledgement (parked `ack_malformed`), never a retry.
    let io = FakeIo::new(vec![Err(IoError::Decode("status 302".into()))]);
    let ex = exporter(&io);
    let err = ex.export_projected(&[projected(1)]).unwrap_err();
    assert_eq!(err, OtlpExportError::MalformedAck);
    assert_eq!(ex.stats().redirects_refused, 0);
}

fn halt_span() -> ProjectedSpan {
    let text = |v: &str| AttrValue::Str(v.into());
    ProjectedSpan {
        trace_id: [4; 16],
        span_id: [5; 8],
        parent_span_id: None,
        name: "maos.halt".into(),
        kind: SpanKind::Internal,
        start_ns: 7,
        end_ns: 7,
        attributes: vec![
            ("maos.halt_id", text("h1")),
            ("maos.tag", text("claim.vulnerability")),
            ("maos.predicate_kind", text("on_value_above")),
            ("maos.threshold", text("0.5")),
            ("maos.value_band", text("over")),
            ("maos.frame_id", text("a0000000000000000000000000000001")),
            ("maos.timing", text("row_commit")),
        ],
    }
}

#[test]
fn a_projected_halt_span_is_admitted_under_its_schema_keys_and_nothing_else() {
    let io = FakeIo::new(vec![Ok(ok("{}"))]);
    let ex = exporter(&io);
    let mut span = halt_span();
    span.attributes.extend([
        // A content key, a GenAI key that is not a halt key, a label failing its rule, a frame
        // id that is not 32 hex digits and a value of the wrong type: five refusals.
        (
            "gen_ai.input.messages",
            AttrValue::Str("PROMPT-MARKER".into()),
        ),
        ("maos.mcp.server", AttrValue::Str("srv-marker".into())),
        (
            "maos.tag",
            AttrValue::Str("victim.person@example.com".into()),
        ),
        ("maos.frame_id", AttrValue::Str("not-a-frame-id".into())),
        ("maos.value_band", AttrValue::Int(3)),
    ]);
    assert_eq!(ex.export_projected(&[span]), Ok(1));

    let body = &io.requests()[0].body;
    for (key, value) in [
        ("maos.halt_id", "h1"),
        ("maos.tag", "claim.vulnerability"),
        ("maos.predicate_kind", "on_value_above"),
        ("maos.threshold", "0.5"),
        ("maos.value_band", "over"),
        ("maos.frame_id", "a0000000000000000000000000000001"),
        ("maos.timing", "row_commit"),
    ] {
        assert!(
            body.contains(&format!(
                "{{\"key\":\"{key}\",\"value\":{{\"stringValue\":\"{value}\"}}}}"
            )),
            "{key} must arrive: {body}"
        );
    }
    for refused in [
        "PROMPT-MARKER",
        "srv-marker",
        "victim.person",
        "not-a-frame-id",
    ] {
        assert!(!body.contains(refused), "{refused} must not reach the wire");
    }
    assert!(body.contains("\"status\":{\"code\":2}"), "status Error");
    assert!(body.contains("\"kind\":1"), "INTERNAL");
    let stats = ex.stats();
    assert_eq!((stats.exported_spans, stats.filtered_attrs), (1, 5));
}

#[test]
fn halt_keys_are_admitted_on_no_other_projected_span() {
    let io = FakeIo::new(vec![Ok(ok("{}"))]);
    let ex = exporter(&io);
    let mut span = projected(1);
    span.attributes
        .push(("maos.halt_id", AttrValue::Str("halt-marker".into())));
    span.attributes
        .push(("maos.value_band", AttrValue::Str("over".into())));
    assert_eq!(ex.export_projected(&[span]), Ok(1));
    let body = &io.requests()[0].body;
    assert!(!body.contains("halt-marker") && !body.contains("maos.value_band"));
    // The content key of `projected` plus the two halt keys.
    assert_eq!(ex.stats().filtered_attrs, 3);
}
