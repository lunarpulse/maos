//! Story 23-3 AC2–AC4 — the pure GenAI projection contract (no endpoint, cursor or transport).

use std::collections::BTreeMap;

use maos_domain::cost::{
    AttributionConfidence, AttributionSource, CostAttributionPayload, CostDimension, PrincipalRef,
};
use maos_telemetry::durable_projection::HaltFacts;
use maos_telemetry::{
    frame_id_from_hex, project_genai, ulid_string, validated_label, AttrValue, CommittedRow,
    CostFacts, ProjectedSpan, ProjectionError, RowBody, SpanKind, TaskWindow,
    ALLOWED_ATTRIBUTE_KEYS, ERROR_RATE_LIMITED,
};

fn fid(n: u8) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[15] = n;
    b[0] = 0xA0;
    b
}

fn tid(n: u8) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0] = 0x01;
    b[15] = n;
    b
}

fn window(task: u8, pid: u32, name: &str, start: u64, end: u64) -> TaskWindow {
    TaskWindow {
        task_id: tid(task),
        spirit_pid: pid,
        spirit_name: name.into(),
        start_ns: start,
        end_ns: end,
    }
}

fn infer(n: u8, pid: u32, ts: u64, intent: &str) -> CommittedRow {
    CommittedRow {
        insertion_id: i64::from(n),
        frame_id: fid(n),
        timestamp_ns: ts,
        spirit_pid: pid,
        body: RowBody::InferenceCall {
            intent: intent.into(),
        },
    }
}

fn tool(n: u8, pid: u32, ts: u64, intent: &str) -> CommittedRow {
    CommittedRow {
        insertion_id: i64::from(n),
        frame_id: fid(n),
        timestamp_ns: ts,
        spirit_pid: pid,
        body: RowBody::McpInvocation {
            intent: intent.into(),
        },
    }
}

fn cost(
    n: u8,
    pid: u32,
    ts: u64,
    provider: &str,
    model: &str,
    tin: i64,
    tout: i64,
) -> CommittedRow {
    CommittedRow {
        insertion_id: i64::from(n),
        frame_id: fid(n),
        timestamp_ns: ts,
        spirit_pid: pid,
        body: RowBody::CostAttribution(CostFacts {
            provider: provider.into(),
            model: model.into(),
            tokens_in: Some(tin),
            tokens_out: Some(tout),
        }),
    }
}

/// Override the immutable insertion order of a row (frame ids and timestamps stay as built).
fn ins(mut row: CommittedRow, insertion_id: i64) -> CommittedRow {
    row.insertion_id = insertion_id;
    row
}

fn attr<'a>(span: &'a ProjectedSpan, key: &str) -> Option<&'a AttrValue> {
    span.attributes
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

fn s(v: &str) -> AttrValue {
    AttrValue::Str(v.into())
}

/// A task with a call, its cost frame, a tool call and a failed call.
fn fixture() -> (Vec<TaskWindow>, Vec<CommittedRow>) {
    let windows = vec![window(1, 7, "researcher", 100, 900)];
    let rows = vec![
        infer(1, 7, 200, "infer:anthropic->anthropic:claude-sonnet-4"),
        cost(2, 7, 201, "anthropic", "claude-sonnet-4", 120, 30),
        tool(3, 7, 300, "mcp:fixture-mcp/search"),
        infer(4, 7, 400, "infer:openai->unknown:gpt-4o"),
    ];
    (windows, rows)
}

#[test]
fn directed_task_projects_one_trace_with_deterministic_ids_and_exact_usage() {
    let (windows, rows) = fixture();
    let out = project_genai(&windows, &rows).unwrap();
    assert_eq!(out.traces.len(), 1);
    let trace = &out.traces[0];
    assert_eq!(trace.trace_id, tid(1), "trace id is the task ULID bytes");
    assert_eq!(trace.spans.len(), 4);

    let root = &trace.spans[0];
    assert_eq!(root.name, "invoke_agent researcher");
    assert_eq!(root.kind, SpanKind::Internal);
    assert_eq!((root.start_ns, root.end_ns), (100, 900));
    assert_eq!(root.parent_span_id, None);
    assert_eq!(
        attr(root, "gen_ai.operation.name"),
        Some(&s("invoke_agent"))
    );
    assert_eq!(attr(root, "gen_ai.agent.name"), Some(&s("researcher")));
    assert_eq!(
        attr(root, "gen_ai.conversation.id"),
        Some(&s(&ulid_string(&tid(1))))
    );

    let chat = &trace.spans[1];
    assert_eq!(chat.name, "chat claude-sonnet-4");
    assert_eq!(chat.kind, SpanKind::Client);
    assert_eq!(attr(chat, "gen_ai.operation.name"), Some(&s("chat")));
    assert_eq!(
        (chat.start_ns, chat.end_ns),
        (200, 200),
        "point span at row commit"
    );
    assert_eq!(chat.parent_span_id, Some(root.span_id));
    assert_eq!(attr(chat, "gen_ai.provider.name"), Some(&s("anthropic")));
    assert_eq!(
        attr(chat, "gen_ai.usage.input_tokens"),
        Some(&AttrValue::Int(120))
    );
    assert_eq!(
        attr(chat, "gen_ai.usage.output_tokens"),
        Some(&AttrValue::Int(30))
    );
    assert_eq!(attr(chat, "maos.timing"), Some(&s("row_commit")));
    assert_eq!(chat.error_type(), None);

    let exec = &trace.spans[2];
    assert_eq!(exec.name, "execute_tool search");
    assert_eq!(exec.kind, SpanKind::Internal);
    assert_eq!(
        attr(exec, "gen_ai.operation.name"),
        Some(&s("execute_tool")),
        "AC2: the tool span's GenAI operation name"
    );
    assert_eq!(attr(exec, "gen_ai.tool.name"), Some(&s("search")));
    assert_eq!(attr(exec, "maos.mcp.server"), Some(&s("fixture-mcp")));

    let failed = &trace.spans[3];
    assert_eq!(failed.error_type(), Some("_OTHER"));
    assert_eq!(attr(failed, "gen_ai.operation.name"), Some(&s("chat")));
    assert!(
        attr(failed, "gen_ai.usage.input_tokens").is_none(),
        "failure carries no usage"
    );
    assert_eq!(attr(failed, "gen_ai.provider.name"), Some(&s("openai")));

    assert!(trace.usage_reconciled());
    assert_eq!(
        (
            trace.cost_frame_totals.input,
            trace.cost_frame_totals.output
        ),
        (120, 30)
    );
    assert_eq!(out.unattributed_rows, 0);

    let ids: Vec<_> = trace.spans.iter().map(|sp| sp.span_id).collect();
    let unique: std::collections::BTreeSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len());
    assert!(ids.iter().all(|id| *id != [0u8; 8]));
}

#[test]
fn output_is_independent_of_input_order_and_repeats_identically() {
    let (windows, rows) = fixture();
    let baseline = project_genai(&windows, &rows).unwrap();
    let mut reversed = rows.clone();
    reversed.reverse();
    assert_eq!(project_genai(&windows, &reversed).unwrap(), baseline);
    // An at-least-once re-read repeats frames: same spans, same ids, duplicates counted.
    let mut doubled = rows.clone();
    doubled.extend(rows.iter().cloned());
    let again = project_genai(&windows, &doubled).unwrap();
    assert_eq!(again.traces, baseline.traces);
    assert_eq!(again.duplicate_rows, rows.len() as u64);
}

#[test]
fn interleaved_spirits_make_two_traces_with_no_cross_over() {
    let windows = vec![
        window(1, 7, "alpha", 100, 1000),
        window(2, 8, "beta", 150, 1000),
    ];
    let rows = vec![
        infer(1, 7, 200, "infer:anthropic->anthropic:m-a"),
        infer(2, 8, 210, "infer:anthropic->anthropic:m-b"),
        cost(3, 8, 211, "anthropic", "m-b", 5, 6),
        cost(4, 7, 212, "anthropic", "m-a", 1, 2),
        tool(5, 8, 220, "mcp:srv/t8"),
        tool(6, 7, 230, "mcp:srv/t7"),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    assert_eq!(out.traces.len(), 2);
    let a = &out.traces[0];
    let b = &out.traces[1];
    assert_eq!((a.trace_id, b.trace_id), (tid(1), tid(2)));
    let names = |t: &maos_telemetry::ProjectedTrace| {
        t.spans.iter().map(|sp| sp.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(
        names(a),
        ["invoke_agent alpha", "chat m-a", "execute_tool t7"]
    );
    assert_eq!(
        names(b),
        ["invoke_agent beta", "chat m-b", "execute_tool t8"]
    );
    assert_eq!(
        attr(&a.spans[1], "gen_ai.usage.input_tokens"),
        Some(&AttrValue::Int(1))
    );
    assert_eq!(
        attr(&b.spans[1], "gen_ai.usage.input_tokens"),
        Some(&AttrValue::Int(5))
    );
    assert!(a.usage_reconciled() && b.usage_reconciled());
}

#[test]
fn window_bound_is_enforced_rows_outside_are_counted_not_exported() {
    // Same Spirit, a row before accept and one after the terminal row: joining by pid alone
    // would pull both into the trace.
    let windows = vec![window(1, 7, "alpha", 100, 500)];
    let rows = vec![
        tool(1, 7, 99, "mcp:srv/before"),
        tool(2, 7, 100, "mcp:srv/at-start"),
        tool(3, 7, 500, "mcp:srv/at-end"),
        tool(4, 7, 501, "mcp:srv/after"),
        tool(5, 9, 300, "mcp:srv/other-spirit"),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    let names: Vec<_> = out.traces[0]
        .spans
        .iter()
        .map(|sp| sp.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "invoke_agent alpha",
            "execute_tool at-start",
            "execute_tool at-end"
        ]
    );
    assert_eq!(out.unattributed_rows, 3);
}

#[test]
fn ambiguous_windows_fail_closed() {
    let overlap = [window(1, 7, "a", 100, 500), window(2, 7, "a", 500, 900)];
    assert_eq!(
        project_genai(&overlap, &[]).unwrap_err(),
        ProjectionError::OverlappingWindows { spirit_pid: 7 }
    );
    assert_eq!(
        project_genai(&[window(1, 7, "a", 9, 3)], &[]).unwrap_err(),
        ProjectionError::InvertedWindow { task_id: tid(1) }
    );
    assert_eq!(
        project_genai(&[window(1, 7, "a", 1, 2), window(1, 8, "b", 1, 2)], &[]).unwrap_err(),
        ProjectionError::DuplicateTask { task_id: tid(1) }
    );
    // Different Spirits may overlap in time.
    assert!(project_genai(&[window(1, 7, "a", 1, 9), window(2, 8, "b", 1, 9)], &[]).is_ok());
}

#[test]
fn rate_limited_row_is_a_failed_chat_span_without_usage() {
    let windows = vec![window(1, 7, "alpha", 100, 500)];
    let rows = vec![CommittedRow {
        insertion_id: 1,
        frame_id: fid(1),
        timestamp_ns: 200,
        spirit_pid: 7,
        body: RowBody::RateLimited {
            provider_id: "anthropic".into(),
        },
    }];
    let out = project_genai(&windows, &rows).unwrap();
    let span = &out.traces[0].spans[1];
    assert_eq!(span.name, "chat");
    assert_eq!(span.error_type(), Some(ERROR_RATE_LIMITED));
    assert_eq!(span.error_type(), Some("rate_limited"));
    assert_eq!(attr(span, "gen_ai.provider.name"), Some(&s("anthropic")));
    assert!(attr(span, "gen_ai.usage.input_tokens").is_none());
    assert!(attr(span, "gen_ai.request.model").is_none());
}

#[test]
fn cost_totals_are_exact_and_unpaired_costs_break_reconciliation_visibly() {
    let windows = vec![window(1, 7, "alpha", 0, 10_000)];
    let big = i64::MAX;
    let rows = vec![
        infer(1, 7, 10, "infer:anthropic->anthropic:m"),
        cost(2, 7, 11, "anthropic", "m", big, 1),
        infer(3, 7, 20, "infer:anthropic->anthropic:m"),
        cost(4, 7, 21, "anthropic", "m", big, 2),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    let t = &out.traces[0];
    let expected = 2 * big as u128;
    assert_eq!(t.cost_frame_totals.input, expected, "no saturation or wrap");
    assert_eq!(t.cost_frame_totals.output, 3);
    assert!(t.usage_reconciled());

    // A cost frame with no call row: counted, and the trace no longer reconciles.
    let mut with_orphan = rows.clone();
    with_orphan.push(cost(5, 7, 30, "anthropic", "m", 4, 4));
    let out = project_genai(&windows, &with_orphan).unwrap();
    assert_eq!(out.unpaired_cost_rows, 1);
    assert!(!out.traces[0].usage_reconciled());

    // A call whose cost frame is missing carries no usage.
    let out = project_genai(&windows, &rows[..1]).unwrap();
    assert_eq!(out.unpaired_calls, 1);
    assert!(attr(&out.traces[0].spans[1], "gen_ai.usage.input_tokens").is_none());

    // A negative dimension is never exported or summed.
    let neg = vec![
        infer(1, 7, 10, "infer:a->a:m"),
        cost(2, 7, 11, "a", "m", -5, 1),
    ];
    let out = project_genai(&windows, &neg).unwrap();
    assert_eq!(out.invalid_cost_rows, 1);
    assert_eq!(out.traces[0].cost_frame_totals.input, 0);
}

#[test]
fn pairing_matches_provider_and_model_and_keeps_order() {
    let windows = vec![window(1, 7, "alpha", 0, 1000)];
    let rows = vec![
        infer(1, 7, 10, "infer:anthropic->anthropic:m1"),
        infer(2, 7, 11, "infer:anthropic->anthropic:m2"),
        cost(3, 7, 12, "anthropic", "m2", 20, 20),
        cost(4, 7, 13, "anthropic", "m1", 10, 10),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    let spans = &out.traces[0].spans;
    assert_eq!(
        attr(&spans[1], "gen_ai.usage.input_tokens"),
        Some(&AttrValue::Int(10))
    );
    assert_eq!(
        attr(&spans[2], "gen_ai.usage.input_tokens"),
        Some(&AttrValue::Int(20))
    );
}

fn input_of(span: &ProjectedSpan) -> Option<&AttrValue> {
    attr(span, "gen_ai.usage.input_tokens")
}

#[test]
fn same_pid_tasks_same_provider_model_default_and_m2_identical_timestamp_cost_sorts_first() {
    // Two tasks of PID 7, same provider; per task a default call and an m2 call. Every row of
    // a task shares one timestamp and the cost frames' ids sort BEFORE the call frames: only
    // the database insertion order can pair them.
    let windows = vec![
        window(1, 7, "alpha", 100, 200),
        window(2, 7, "alpha", 300, 400),
    ];
    let mut rows = vec![
        // Task A.
        ins(infer(20, 7, 150, "infer:anthropic->anthropic:default"), 1),
        ins(infer(21, 7, 150, "infer:anthropic->anthropic:m2"), 2),
        ins(cost(10, 7, 150, "anthropic", "m2", 20, 2), 3),
        ins(cost(11, 7, 150, "anthropic", "claude-default", 10, 1), 4),
        // Task B.
        ins(infer(22, 7, 350, "infer:anthropic->anthropic:m2"), 5),
        ins(infer(23, 7, 350, "infer:anthropic->anthropic:default"), 6),
        ins(cost(12, 7, 350, "anthropic", "claude-default", 7, 7), 7),
        ins(cost(13, 7, 350, "anthropic", "m2", 40, 4), 8),
    ];
    let baseline = project_genai(&windows, &rows).unwrap();
    rows.reverse();
    assert_eq!(project_genai(&windows, &rows).unwrap(), baseline);

    assert_eq!(baseline.traces.len(), 2);
    assert_eq!(
        (baseline.unpaired_cost_rows, baseline.unpaired_calls),
        (0, 0)
    );
    assert_eq!(baseline.unattributed_rows, 0);
    // Spans of equal timestamp are ordered by frame id: A: default(20), m2(21); B: m2(22), default(23).
    let a = &baseline.traces[0];
    assert_eq!(a.spans[1].name, "chat");
    assert_eq!(input_of(&a.spans[1]), Some(&AttrValue::Int(10)));
    assert_eq!(a.spans[2].name, "chat m2");
    assert_eq!(input_of(&a.spans[2]), Some(&AttrValue::Int(20)));
    let b = &baseline.traces[1];
    assert_eq!(b.spans[1].name, "chat m2");
    assert_eq!(input_of(&b.spans[1]), Some(&AttrValue::Int(40)));
    assert_eq!(b.spans[2].name, "chat");
    assert_eq!(input_of(&b.spans[2]), Some(&AttrValue::Int(7)));
    // Span attribution reconciles with the per-window totals.
    assert_eq!(
        (a.cost_frame_totals.input, a.cost_frame_totals.output),
        (30, 3)
    );
    assert_eq!(
        (b.cost_frame_totals.input, b.cost_frame_totals.output),
        (47, 11)
    );
    assert!(a.usage_reconciled() && b.usage_reconciled());
}

#[test]
fn pending_never_carries_across_same_pid_tasks_or_unattributed_input() {
    let windows = vec![
        window(1, 7, "alpha", 100, 200),
        window(2, 7, "alpha", 300, 400),
    ];
    let rows = vec![
        // Unattributed call and cost in the gap between the tasks: counted, never paired.
        ins(infer(1, 7, 250, "infer:anthropic->anthropic:m2"), 1),
        // Task A's call never receives a cost frame.
        ins(infer(2, 7, 150, "infer:anthropic->anthropic:m2"), 2),
        // Task B's cost frame must not pair with either earlier call.
        ins(cost(3, 7, 350, "anthropic", "m2", 9, 9), 3),
        // An unattributed cost frame is counted once and pairs with nothing.
        ins(cost(4, 7, 260, "anthropic", "m2", 1, 1), 4),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    assert_eq!(out.unattributed_rows, 2);
    assert_eq!(out.unpaired_cost_rows, 1);
    assert_eq!(out.unpaired_calls, 1);
    assert!(input_of(&out.traces[0].spans[1]).is_none());
    assert_eq!(out.traces[1].spans.len(), 1);
    assert!(!out.traces[1].usage_reconciled());
    assert_eq!(out.traces[1].cost_frame_totals.input, 9);
}

#[test]
fn exact_model_beats_model_less_fallback_and_ambiguous_fallback_stays_unpaired() {
    let windows = vec![window(1, 7, "alpha", 0, 1000)];
    // Exact m2 wins even though the model-less call is older.
    let rows = vec![
        infer(1, 7, 10, "infer:anthropic->anthropic:default"),
        infer(2, 7, 11, "infer:anthropic->anthropic:m2"),
        cost(3, 7, 12, "anthropic", "m2", 5, 5),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    assert!(input_of(&out.traces[0].spans[1]).is_none());
    assert_eq!(input_of(&out.traces[0].spans[2]), Some(&AttrValue::Int(5)));
    assert_eq!(out.unpaired_calls, 1);

    // Two model-less candidates and no exact match: the fallback is ambiguous, so unpaired.
    let rows = vec![
        infer(1, 7, 10, "infer:anthropic->anthropic:default"),
        infer(2, 7, 11, "infer:anthropic->anthropic:default"),
        cost(3, 7, 12, "anthropic", "claude-x", 5, 5),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    assert_eq!(out.unpaired_cost_rows, 1);
    assert_eq!(out.unpaired_calls, 2);
    assert!(input_of(&out.traces[0].spans[1]).is_none());
    assert!(input_of(&out.traces[0].spans[2]).is_none());
}

#[test]
fn pairing_follows_insertion_order_not_timestamps() {
    let windows = vec![window(1, 7, "alpha", 0, 1000)];
    // Call X (ts 20) was inserted after call Y (ts 10); both costs carry earlier timestamps
    // than the calls but are inserted later.
    let mut rows = vec![
        ins(infer(1, 7, 20, "infer:anthropic->anthropic:m"), 2),
        ins(infer(2, 7, 10, "infer:anthropic->anthropic:m"), 1),
        ins(cost(3, 7, 5, "anthropic", "m", 1, 1), 3),
        ins(cost(4, 7, 6, "anthropic", "m", 2, 2), 4),
    ];
    let baseline = project_genai(&windows, &rows).unwrap();
    rows.reverse();
    assert_eq!(project_genai(&windows, &rows).unwrap(), baseline);
    let spans = &baseline.traces[0].spans;
    // Spans are in (timestamp, frame id) order: Y (ts 10) first, then X (ts 20).
    assert_eq!(input_of(&spans[1]), Some(&AttrValue::Int(1)));
    assert_eq!(input_of(&spans[2]), Some(&AttrValue::Int(2)));
    assert!(baseline.traces[0].usage_reconciled());
}

#[test]
fn model_and_tool_extraction_is_validated_not_repaired() {
    let windows = vec![window(1, 7, "alpha", 0, 1000)];
    let rows = vec![
        infer(1, 7, 10, "infer:ollama->ollama:llama3:8b"),
        infer(2, 7, 11, "infer:anthropic->anthropic:default"),
        infer(3, 7, 12, "infer:anthropic->anthropic:jane.doe@example.com"),
        infer(4, 7, 13, "garbage"),
        tool(5, 7, 14, "mcp:srv/path/tool"),
        tool(6, 7, 15, "mcp:srv/call me ishmael"),
        tool(7, 7, 16, "no-mcp-shape"),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    let spans = &out.traces[0].spans;
    assert_eq!(spans[1].name, "chat llama3:8b");
    assert_eq!(spans[2].name, "chat");
    assert!(
        attr(&spans[2], "gen_ai.request.model").is_none(),
        "default is not a model"
    );
    assert_eq!(spans[3].name, "chat");
    assert!(attr(&spans[3], "gen_ai.request.model").is_none());
    assert_eq!(spans[4].name, "chat");
    assert_eq!(spans[4].error_type(), Some("_OTHER"));
    assert_eq!(spans[5].name, "execute_tool path/tool");
    assert_eq!(spans[6].name, "execute_tool");
    assert_eq!(attr(&spans[6], "maos.mcp.server"), Some(&s("srv")));
    assert_eq!(spans[7].name, "execute_tool");
    assert!(out.rejected_labels >= 2);
    assert_eq!(out.malformed_intents, 2);

    assert_eq!(validated_label("gpt-4o"), Some("gpt-4o"));
    for bad in [
        "",
        "a b",
        "x@y.z",
        "sk-abcdef",
        "ghp_abcdef",
        "AKIAIOSFODNN7EXAMPLE",
        "0123456789abcdef0123456789abcdef",
        "tool;rm",
    ] {
        assert_eq!(validated_label(bad), None, "{bad}");
    }
    assert_eq!(
        validated_label("disk-model"),
        Some("disk-model"),
        "boundary-aware prefix"
    );
    assert_eq!(validated_label(&"a".repeat(129)), None);
}

#[test]
fn consumer_privacy_planted_content_never_reaches_any_span_byte() {
    const SECRET: &str = "sk-live-PLANTEDSECRET0123";
    const EMAIL: &str = "victim.person@example.com";
    const MARKER: &str = "ZEBRA-MARKER-SENTENCE";
    const PRINCIPAL: &str = "principal-planted-9f3c";
    // `task_ref` is deliberately not planted here: `CostAttributionPayload`, the only typed
    // input of `CostFacts::from_payload`, has no `task_ref` field (it lives on the wrapping
    // `CostFrameBody`, which this layer never sees), so an assertion on it could never fail.
    // The consumer-level witness in `otlp_privacy_23_3.rs` plants a `task_ref` in a real kind-29
    // row and scans every byte the collector receives.

    // Kind 29 enters through the typed payload: principal and attribution are on the domain
    // type and must not survive `CostFacts::from_payload`.
    let mut dims = BTreeMap::new();
    dims.insert(CostDimension::TokensIn, 11);
    dims.insert(CostDimension::TokensOut, 22);
    let payload = CostAttributionPayload {
        schema_version: 2,
        timestamp_ns: 1,
        spirit_pid: 7,
        provider: "anthropic".into(),
        model: "m".into(),
        principal: PrincipalRef::Resolved {
            principal_id: PRINCIPAL.into(),
        },
        attribution_source: AttributionSource::SessionPrincipal,
        attribution_confidence: AttributionConfidence::Exact,
        dimensions: dims,
    };
    let facts = CostFacts::from_payload(&payload);
    assert_eq!((facts.tokens_in, facts.tokens_out), (Some(11), Some(22)));

    // The prompt and tool arguments have no field to travel in. What a hostile intent can try
    // is a label, and labels are validated.
    let windows = vec![window(1, 7, &format!("agent {EMAIL}"), 0, 1000)];
    let rows = vec![
        infer(1, 7, 10, &format!("infer:anthropic->anthropic:{SECRET}")),
        CommittedRow {
            insertion_id: 2,
            frame_id: fid(2),
            timestamp_ns: 11,
            spirit_pid: 7,
            body: RowBody::CostAttribution(facts),
        },
        infer(3, 7, 12, &format!("infer:{MARKER}->{EMAIL}:m")),
        tool(4, 7, 13, &format!("mcp:{EMAIL}/{MARKER} {SECRET}")),
        tool(5, 7, 14, &format!("mcp:srv/{SECRET}")),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    let scan = format!("{out:?}");
    for planted in [SECRET, EMAIL, MARKER, PRINCIPAL, "planted", "PLANTED"] {
        assert!(!scan.contains(planted), "leaked {planted}");
    }
    assert!(out.rejected_labels >= 5);
    // The legitimate cost data still arrives.
    assert_eq!(out.traces[0].cost_frame_totals.input, 11);
}

#[test]
fn every_emitted_attribute_key_is_allow_listed_and_content_keys_are_absent() {
    let (windows, mut rows) = fixture();
    rows.push(CommittedRow {
        insertion_id: 9,
        frame_id: fid(9),
        timestamp_ns: 500,
        spirit_pid: 7,
        body: RowBody::RateLimited {
            provider_id: "anthropic".into(),
        },
    });
    let out = project_genai(&windows, &rows).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for sp in out.traces.iter().flat_map(|t| &t.spans) {
        let operation = sp
            .name
            .split_once(' ')
            .map_or(sp.name.as_str(), |(op, _)| op);
        let schema = maos_telemetry::SPAN_SCHEMA
            .iter()
            .find(|entry| entry.span_name == operation)
            .expect("emitted operation is part of the documented schema");
        for required in schema.required_attrs {
            assert!(
                attr(sp, required).is_some(),
                "{operation} missing {required}"
            );
        }
        for (key, _) in &sp.attributes {
            assert!(
                ALLOWED_ATTRIBUTE_KEYS.contains(key),
                "{key} not allow-listed"
            );
            assert!(
                schema.required_attrs.contains(key) || schema.conditional_attrs.contains(key),
                "{operation} emitted {key} outside its schema"
            );
            seen.insert(*key);
        }
    }
    assert!(seen.contains("gen_ai.usage.input_tokens") && seen.contains("error.type"));
    for content in [
        "gen_ai.input.messages",
        "gen_ai.output.messages",
        "gen_ai.system_instructions",
        "gen_ai.tool.call.arguments",
        "gen_ai.tool.call.result",
        "gen_ai.tool.definitions",
        "gen_ai.prompt.variables",
    ] {
        assert!(!ALLOWED_ATTRIBUTE_KEYS.contains(&content), "{content}");
    }
}

#[test]
fn ids_and_helpers() {
    assert_eq!(
        frame_id_from_hex("a0000000000000000000000000000001"),
        Some(fid(1))
    );
    assert_eq!(frame_id_from_hex("zz"), None);
    assert_eq!(ulid_string(&[0u8; 16]), "00000000000000000000000000");
    assert_eq!(ulid_string(&[0xFF; 16]), "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
    // The same frame id yields the same span id across runs of the projection.
    let (w, r) = fixture();
    let a = project_genai(&w, &r).unwrap();
    let b = project_genai(&w, &r).unwrap();
    assert_eq!(a.traces[0].spans[1].span_id, b.traces[0].spans[1].span_id);
}

// ---------------------------------------------------------------------------------------------
// `maos.halt` (D-23-3-14 A): a kind-3 raise projects to one point span, its own trace
// ---------------------------------------------------------------------------------------------

fn halt(
    n: u8,
    pid: u32,
    ts: u64,
    (halt_id, tag, policy_id): (&str, &str, &str),
    value: f32,
    threshold: Option<f32>,
) -> CommittedRow {
    CommittedRow {
        insertion_id: i64::from(n),
        frame_id: fid(n),
        timestamp_ns: ts,
        spirit_pid: pid,
        body: RowBody::Halt(HaltFacts {
            halt_id: halt_id.into(),
            tag: tag.into(),
            policy_id: policy_id.into(),
            value,
            threshold,
        }),
    }
}

const HALT_KEYS: [&str; 7] = [
    "maos.halt_id",
    "maos.tag",
    "maos.predicate_kind",
    "maos.threshold",
    "maos.value_band",
    "maos.frame_id",
    "maos.timing",
];

#[test]
fn a_halt_raise_projects_to_one_error_point_span_with_exactly_the_schema_attributes() {
    let windows = vec![window(1, 7, "researcher", 100, 900)];
    let rows = vec![
        halt(
            1,
            7,
            200,
            ("01HALTRAISE", "claim.vulnerability", "on_value_above"),
            0.8125,
            Some(0.5),
        ),
        halt(2, 7, 300, ("h2", "tag", "policy"), 0.1875, None),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    assert_eq!(out.traces.len(), 1);
    let spans = &out.traces[0].spans;
    assert_eq!(spans.len(), 3, "invoke_agent and the two halts");

    let with_threshold = &spans[1];
    assert_eq!(with_threshold.name, "maos.halt");
    assert_eq!(with_threshold.kind, SpanKind::Internal);
    assert!(with_threshold.is_error(), "status Error");
    assert_eq!(with_threshold.error_type(), None);
    assert_eq!((with_threshold.start_ns, with_threshold.end_ns), (200, 200));
    assert_eq!(
        with_threshold.trace_id,
        fid(1),
        "its own trace: the frame id"
    );
    assert_eq!(with_threshold.parent_span_id, None);
    let keys: Vec<&str> = with_threshold.attributes.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, HALT_KEYS);
    assert_eq!(
        attr(with_threshold, "maos.halt_id"),
        Some(&s("01HALTRAISE"))
    );
    assert_eq!(
        attr(with_threshold, "maos.tag"),
        Some(&s("claim.vulnerability"))
    );
    assert_eq!(
        attr(with_threshold, "maos.predicate_kind"),
        Some(&s("on_value_above")),
        "the predicate kind is the policy id, as in HaltTelemetryEntry"
    );
    assert_eq!(attr(with_threshold, "maos.threshold"), Some(&s("0.5")));
    assert_eq!(attr(with_threshold, "maos.value_band"), Some(&s("over")));
    assert_eq!(
        attr(with_threshold, "maos.frame_id"),
        Some(&s("a0000000000000000000000000000001"))
    );
    assert_eq!(attr(with_threshold, "maos.timing"), Some(&s("row_commit")));

    let without = &spans[2];
    assert_eq!(attr(without, "maos.threshold"), Some(&s("none")));
    assert_eq!(attr(without, "maos.value_band"), Some(&s("unknown")));
    assert_eq!((without.start_ns, without.end_ns), (300, 300));
    assert!(without.is_error());

    // The schema entry lists exactly these attributes (infrastructure keys travel on the
    // resource and scope).
    let entry = maos_telemetry::SPAN_SCHEMA
        .iter()
        .find(|entry| entry.span_name == "maos.halt")
        .unwrap();
    for required in entry.required_attrs {
        let infra = [
            "service.name",
            "service.instance.id",
            "otel.scope.name",
            "otel.scope.version",
        ];
        assert!(
            infra.contains(required) || attr(with_threshold, required).is_some(),
            "{required} missing"
        );
    }
    for key in keys {
        assert!(
            entry.required_attrs.contains(&key) || entry.conditional_attrs.contains(&key),
            "{key} is outside the schema"
        );
    }

    // The raw value never appears anywhere in the projection.
    let scan = format!("{out:?}");
    for raw in ["0.8125", "0.1875"] {
        assert!(!scan.contains(raw), "raw value {raw} leaked");
    }
}

#[test]
fn the_value_band_follows_the_live_bucketing_and_ids_depend_only_on_the_frame_id() {
    let bands: Vec<String> = [(0.9, 0.5), (0.5, 0.5), (0.1, 0.5)]
        .into_iter()
        .map(|(value, threshold)| {
            let out = project_genai(
                &[window(1, 7, "a", 1, 9)],
                &[halt(1, 7, 5, ("h", "t", "p"), value, Some(threshold))],
            )
            .unwrap();
            match attr(&out.traces[0].spans[1], "maos.value_band") {
                Some(AttrValue::Str(band)) => band.clone(),
                other => panic!("no band: {other:?}"),
            }
        })
        .collect();
    assert_eq!(bands, ["over", "at", "under"]);

    // The same frame id under another task and Spirit: same trace id and span id.
    let first = project_genai(
        &[window(1, 7, "a", 1, 9)],
        &[halt(3, 7, 5, ("h", "t", "p"), 1.0, None)],
    )
    .unwrap();
    let second = project_genai(
        &[window(2, 8, "b", 50, 90)],
        &[halt(3, 8, 60, ("h", "t", "p"), 1.0, None)],
    )
    .unwrap();
    let (a, b) = (&first.traces[0].spans[1], &second.traces[0].spans[1]);
    assert_eq!((a.trace_id, a.span_id), (b.trace_id, b.span_id));
    assert_eq!(a.trace_id, fid(3));
    assert_ne!(a.span_id, [0; 8]);
    // Repeating the projection repeats the span exactly.
    assert_eq!(
        first,
        project_genai(
            &[window(1, 7, "a", 1, 9)],
            &[halt(3, 7, 5, ("h", "t", "p"), 1.0, None)],
        )
        .unwrap()
    );
}

#[test]
fn a_refused_halt_label_is_omitted_and_counted_and_an_unattributed_halt_is_not_exported() {
    let windows = vec![window(1, 7, "a", 100, 900)];
    let rows = vec![
        halt(
            1,
            7,
            200,
            (
                "sk-live-PLANTEDSECRET0123",
                "victim.person@example.com",
                "p",
            ),
            1.0,
            Some(0.5),
        ),
        // Outside every window: counted, not exported.
        halt(2, 7, 5_000, ("h", "t", "p"), 1.0, Some(0.5)),
    ];
    let out = project_genai(&windows, &rows).unwrap();
    let spans = &out.traces[0].spans;
    assert_eq!(spans.len(), 2);
    let halt_span = &spans[1];
    assert_eq!(attr(halt_span, "maos.halt_id"), None);
    assert_eq!(attr(halt_span, "maos.tag"), None);
    assert_eq!(attr(halt_span, "maos.predicate_kind"), Some(&s("p")));
    assert_eq!(
        out.rejected_labels, 2,
        "the halt_id and the tag of the first row"
    );
    assert_eq!(out.unattributed_rows, 1);
    let scan = format!("{out:?}");
    assert!(!scan.contains("PLANTEDSECRET") && !scan.contains("victim.person"));
}
