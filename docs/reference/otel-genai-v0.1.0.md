# OpenTelemetry GenAI trace projection

MAOS pins the GenAI semantic conventions to `semantic-conventions-genai` `v0.1.0` (`d0e74ba6c48b`, status Development). Development conventions can change incompatibly; MAOS pins by tag and does not follow them. The OTLP instrumentation scope carries `maos.semconv.genai = "0.1.0"`. The authoritative span table is `maos_telemetry::SPAN_SCHEMA`; the table below lists every entry of it.

## Spans and attributes

| Span name | Kind | Status | Always sent | Sent when available and valid |
|---|---|---|---|---|
| `maos.iac_frame` | INTERNAL | Ok (unset) | `maos.frame_id`, `maos.frame_kind`, `maos.intent`, `service.name`, `service.instance.id`, `otel.scope.name`, `otel.scope.version` | none |
| `maos.capability` (not wired) | INTERNAL | Ok (unset) | `maos.scope_label`, `maos.spirit_pid`, `service.name`, `service.instance.id`, `otel.scope.name`, `otel.scope.version` | none |
| `maos.halt` | INTERNAL | Error | `maos.halt_id`\*, `maos.tag`\*, `maos.predicate_kind`\*, `maos.threshold`, `maos.value_band`, `maos.frame_id`, `service.name`, `service.instance.id`, `otel.scope.name`, `otel.scope.version` | `maos.timing` |
| `invoke_agent [agent]` | INTERNAL | Unset | `gen_ai.operation.name`, `gen_ai.conversation.id` | `gen_ai.agent.name` |
| `chat [model]` | CLIENT | Error when `error.type` is present | `gen_ai.operation.name`, `maos.frame_id`, `maos.timing` | `gen_ai.provider.name`, `gen_ai.request.model`, `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`, `error.type` |
| `execute_tool [tool]` | INTERNAL | Unset | `gen_ai.operation.name`, `maos.frame_id`, `maos.timing` | `gen_ai.tool.name`, `maos.mcp.server` |

Square brackets indicate an optional validated suffix (a space and the label), not literal brackets in the emitted name.

\* `SPAN_SCHEMA` lists these three as required, but they are labels and are not always sent: on the projected `maos.halt` span each is omitted when its label is refused, and the raise's `tag` and `policy_id` may be empty (an empty value is refused). See Halt spans.

The live spans are emitted by the sink when a kernel site calls it; today only `maos.iac_frame` has a production call site. The projected spans come from committed audit rows: `invoke_agent`, `chat` and `execute_tool` after a directed task ends, and `maos.halt` for a halt raise. `maos.capability` is not projected (see Capability spans). On the live spans, `service.name`, `service.instance.id`, `otel.scope.name` and `otel.scope.version` travel as OTLP resource and scope fields, not as span attributes (`LIVE_INFRA_ATTRS`). The live exporter sends only the keys of `LIVE_EXPORT_ALLOW`, each under its admission rule, and drops and counts anything else:

| Live span | Attribute | Admission rule |
|---|---|---|
| `maos.iac_frame` | `maos.frame_id` | exactly 32 hex digits |
| `maos.iac_frame` | `maos.frame_kind`, `maos.intent` | label |
| `maos.capability` | `maos.scope_label` | label |
| `maos.capability` | `maos.spirit_pid` | 64-bit integer |
| `maos.halt` | `maos.frame_id` | exactly 32 hex digits |
| `maos.halt` | `maos.halt_id`, `maos.tag`, `maos.predicate_kind`, `maos.threshold`, `maos.value_band` | label |

The projected GenAI spans may carry only the keys of `ALLOWED_ATTRIBUTE_KEYS` (twelve): `gen_ai.operation.name`, `gen_ai.agent.name`, `gen_ai.conversation.id`, `gen_ai.provider.name`, `gen_ai.request.model`, `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`, `gen_ai.tool.name`, `error.type`, `maos.mcp.server`, `maos.frame_id`, `maos.timing`. The projected `maos.halt` span has its own keys (see Halt spans).

A `chat` span with `error.type` has error status. A provider rate limit appears as `error.type = rate_limited` without token usage; a failed inference call whose cause the row does not record carries `error.type = _OTHER`. MCP transport failures leave no audit row and are not visible to the projector.

## Never emitted

MAOS never sends `gen_ai.input.messages`, `gen_ai.output.messages`, `gen_ai.system_instructions`, `gen_ai.tool.call.arguments`, `gen_ai.tool.call.result`, `gen_ai.tool.definitions`, or `gen_ai.prompt.variables`. It does not export principal, attribution, or task-reference fields. From halt rows it never exports the raw value, `derived_from` or any carry field (see Halt spans). Any key outside the allow-lists above is dropped, never exported.

## Label rule

Every string attribute value that names an agent, model, provider, tool, MCP server or live label is a label (`validated_label`): 1 to 128 ASCII characters from `[A-Za-z0-9._:/+-]`. A value is refused, not repaired, when it has a character outside that set, a run of 32 or more hex digits, or a credential-shaped prefix at a token boundary (`sk-`, `ghp_`, `gho_`, `ghs_`, `ghu_`, `ghc_`, `ghr_`, `AKIA`, `ASIA`, `AIza`, `ya29.`, `xox`, `eyJ`). A refused optional attribute is omitted; a refused suffix leaves the bare span name.

Several labels come from Spirit-influenced fields: the model id (`gen_ai.request.model`, and the `chat` name suffix), the tool name (`gen_ai.tool.name`, and the `execute_tool` name suffix) and the halt's `halt_id`, `tag` and policy id (`maos.halt_id`, `maos.tag`, `maos.predicate_kind`). A Spirit can choose what those say within the label rule. That is a bounded label channel to the operator-owned collector, not a content leak: it carries at most 128 characters of the closed set per value and never prompt, argument or result content.

## Trace, clock and task join

The trace ID is the directed task ULID. A committed accept row and a committed terminal row bound the window of the task's Spirit. The projector joins call and cost rows of that Spirit that lie inside the window, in audit insertion order; a row of the Spirit outside any open window is counted as unattributed and not exported.

Model and tool spans are points at the committed row timestamp (start equals end, `maos.timing = row_commit`); they are not measurements of call latency. The `invoke_agent` span runs from the accept row to the terminal row. Timestamps are the host wall clock at insert; they preserve host clock adjustments, which are visible and never corrected.

## Halt spans (`maos.halt`)

A kind-3 row that is a halt **raise** projects to one `maos.halt` span (`SPAN_SCHEMA` lists its attributes; the table above is rendered from it):

| Attribute | Value |
|---|---|
| `maos.halt_id` | the raise's `halt_id` (label) |
| `maos.tag` | the raise's `tag` (label; omitted when empty or refused) |
| `maos.predicate_kind` | the raise's `policy_id` (label); the same convention as the live sink's `HaltTelemetryEntry::to_span_attrs` |
| `maos.threshold` | the threshold as the live sink formats it: the number as text, `none` when the raise has none |
| `maos.value_band` | `over`, `at`, `under`, or `unknown` (no threshold): `HaltSpanAttrs::bucket_value(value, threshold)` |
| `maos.frame_id` | the row's frame id, 32 hex digits |
| `maos.timing` | `row_commit` |

The span has kind INTERNAL and status Error. It is a point at the row's committed timestamp (start equals end). Its ids derive only from the row's frame id: the trace ID is the 16 bytes of the frame id (a halt is its own trace, not part of the task trace), the span ID is a fixed hash of those bytes and the span has no parent. A refused label (`maos.halt_id`, `maos.tag` or `maos.predicate_kind`) is omitted, as for the model and tool labels, and counted in `rejected_labels`. The exporter admits a `maos.halt` span's attributes only under the keys and rules above (the halt keys of `LIVE_EXPORT_ALLOW`, plus `maos.timing`); a key outside them is dropped and counted, and no halt key passes on any other projected span.

Which kind-3 rows are raises: a row written by the kernel (no sender, no addressee) whose payload is the typed halt payload with a non-empty `halt_id` and no `terminal_state`. These kind-3 rows are not raises and project nothing: termination markers (empty payload), receipts (`terminal_state`, or the `error` fallback of a receipt), frames a Spirit routed through the bus (a sender or addressee is set), the carry row of a halt carried into a new Spirit incarnation (intent `halt.carried`; the original raise is the row exported) and any row without a `halt_id`. A row that passes those rules and still cannot be read as a raise (not a JSON object, an empty or non-text `halt_id`, a wrongly typed field) is counted as malformed and never guessed.

Never emitted from a halt row: the raw `value` (only its band), `derived_from`, and every carry field (`spirit_id`, `from_boot`, `from_pid`, `to_boot`, `to_pid`). The reader copies out only `halt_id`, `tag`, `policy_id`, `value` and `threshold`.

A halt span is carried in the batch of the directed task whose window holds the raising Spirit, joined by the same rule as the model and tool rows (same Spirit incarnation, between the accept and terminal rows), so it is acknowledged with that batch. A halt is therefore exported only when it is raised inside an open directed-task window that later ends without lapsing. A raise outside any open task window, which is every halt of a Spirit that is not running a directed task, is counted as `unattributed_rows` (reported on the operator status line) and not exported; a halt inside a task that lapses goes with it. Halt spans are at-least-once through the cursor like the GenAI spans: a retry or a restart re-sends them with the same ids.

`maos.halt_id`, `maos.tag` and `maos.predicate_kind` are not always sent: each is a label and is omitted when the label is refused (a character outside the label set, a credential-shaped prefix, a run of 32 or more hex digits, over 128 characters). The raise's `tag` and `policy_id` may be empty, and an empty value is refused, so `maos.tag` or `maos.predicate_kind` is then absent. `maos.threshold`, `maos.value_band`, `maos.frame_id` and `maos.timing` do not depend on a label.

## Capability spans (`maos.capability`): not wired

The projection does not emit `maos.capability`. The span requires `maos.scope_label`, the capability scope enum variant name, and no committed row carries one: the writers of kind-7 rows (distillate, `spirit.upgrade`, skill authoring, yank policy, log recall) each write an unrelated payload with no capability scope. Deriving a label from such a row would put an invented value into an allow-listed attribute, so no kind-7 row is projected. The live `OtelTraceSink::capability_span` exists, but no production call site invokes it. Wiring the span needs a kernel verify site that emits `CapabilitySpanAttrs` (an operator decision); until then the span is not part of what the collector receives.

## Export boundaries

Values are the defaults of `maos_telemetry::durable_projection::Limits`.

| Boundary | Value | Effect |
|---|---|---|
| Rows read per poll (`page_rows`) | 512 | The scan reads at most one page per poll. |
| Concurrent open tasks (`max_open_tasks`) | 64 | At the bound, the oldest open task (lowest accept row) lapses with reason `open_task_limit`. |
| Rows per task (`max_rows_per_task`) | 4096 | A task that would exceed it lapses with reason `row_limit` and is never exported; its later rows count as unattributed. |
| Unacknowledged batches (`max_unacked_batches`) | 32 | At the bound the scan pauses until a batch is acknowledged. |
| Open-task lapse (`open_task_lapse_ns`) | 30 minutes | A task open longer than this lapses with reason `open_too_long` and is never exported. The check runs when the scan has reached the end of the stream. |
| Rotation-floor lapse (`floor_lapse_ns`) | 60 minutes | After the cursor stood still this long with rows owed, the floor lapses and log rotation proceeds. |
| Acknowledged tasks remembered (`max_acked_tasks`) | 128 (hard cap 256) | The cursor file remembers the batches acknowledged above a held cursor; past the bound the oldest is evicted and counted (`acked_evictions`). A task evicted from the set is no longer known as acknowledged, so it is re-sent after a restart (at-least-once). |

A task that lapses is journaled as `otel.task.lapsed` (reasons: `open_too_long`, `open_task_limit`, `row_limit`, `superseded` by a second accept of the same Spirit, `audit_gap`), counted, and never exported. A task interrupted by a crash that leaves no terminal row is never exported: it stays open until it lapses or is superseded.

Journal rows:

- `otel.gap`: rows an expired audit segment removed past the cursor; the cursor parks after the range and open tasks lapse with reason `audit_gap`.
- `otel.task.lapsed`: a task lapsed, as above.
- `otel.floor.lapsed`: the rotation floor lapsed. At-least-once, not once per stall: a crash between the journal row and the state write repeats it.
- `otel.batch.parked`: the collector refused a batch for good (a resend cannot cure it); the batch is released and the cursor may pass it.
- `otel.cursor.reset`: the cursor did not match the log and was replaced by a replay from the oldest retained row.

`otel.gap`, `otel.task.lapsed` and `otel.floor.lapsed` are at-least-once: a crash between the journal row and the state write repeats the row after restart.

## Acknowledgement, retry and parking

The only acknowledgement is a 2xx whose body is one JSON object (`{}`, or an `ExportTraceServiceResponse` object). A 204, an empty 200 or a 2xx whose body is not a JSON object is not an acknowledgement: the batch is parked as `ack_malformed` (journaled, counted). The cursor never moves for anything else.

A batch that is not acknowledged is either parked or held.

Parked: the batch is released, `otel.batch.parked` is journaled with the reason, the cursor may pass it and it is never sent again. The reasons:

- `http_400`: the collector answered 400.
- `http_413`: the collector answered 413.
- `http_422`: the collector answered 422.
- `http_refused`: any other status that is not retried (for example 410 or 418).
- `redirect_refused`: a 3xx answer, or a redirect the policed transport refused; a redirect is never followed.
- `ack_malformed`: a 2xx that is not an acknowledgement (above).
- `partial_rejection`: a valid acknowledgement whose `partialSuccess.rejectedSpans` is above zero; OTLP forbids re-sending it.
- `projection_failed`: the batch could not be turned into OTLP spans; nothing was sent.
- `projection_empty`: the batch projected to no trace; nothing was sent.

Held and retried: a transport failure (connect, timeout, TLS, name resolution, a refused destination) and the statuses 401, 403, 404, 405, 406, 408, 411, 415, 429 and every 5xx. They describe the deployment or the moment, not the batch, so a fixed collector takes the batch later. The backoff is per batch: 500 ms after the first failure, doubling, capped at 30 s; a backing-off batch is handed back unsent while other batches are looked at. There is no retry cap: a batch that keeps failing holds the cursor until the rotation floor lapses (`otel.floor.lapsed`) and log rotation proceeds.

A failed status whose body cannot be read (cut short or timed out) keeps its status: it is held and retried like any other answer with that status. Only a 2xx whose body cannot be read is parked, as `ack_malformed`.

## Operator status line

The exporter writes one `maos: otlp name=value ...` line every 30 seconds. Every counter below is a running total, except `held_batches`, `max_attempt` and `pending_parks`, which are current values.

- Exporter: `drops`, `requests`, `exported_spans`, `export_errors`, `failed_spans`, `redirects_refused`, `malformed_acks`, `rejected_spans`, `filtered_spans`, `filtered_attrs`.
- Projector (the audit reader): `scanned_rows`, `unattributed_rows`, `malformed_rows`, `truncated_rows`, `unmatched_terminals`, `duplicate_accepts`, `lapsed_tasks`, `inverted_windows`, `gaps`, `cursor_resets`, `floor_lapses`, `parked_batches`, `acked_evictions`, `skipped_acknowledged_tasks`, `floor_timer_write_failures`.
- Projection (what the exported batches counted, prefixed `proj_`): `proj_unpaired_cost_rows`, `proj_unpaired_calls`, `proj_invalid_cost_rows`, `proj_rejected_labels`, `proj_malformed_intents`, `proj_duplicate_rows`.
- Loop: `held_batches` (batches waiting for a retry), `max_attempt` (the highest failure count among them), `pending_parks` (parks decided but not yet settled in the journal and cursor), `reader_errors` (an unreadable segment or a refused cursor write; export stopping never shows as zeros) and `settle_errors` (an acknowledgement or park whose journal or cursor write failed).

## Rotation-floor timer

The timer that decides when the rotation floor lapses lives in the cursor file. The file is written on every cursor move while rows are owed. If the cursor file stays unwritable, the timer cannot be saved (`floor_timer_write_failures`), and after a restart the floor holds for up to another lapse interval; `otel.floor.lapsed` is then journaled again (at-least-once). No batch is lost by either: the floor only decides when log rotation may proceed, and the cursor and the acknowledged set decide what is sent.

## Delivery

The collector receives OTLP over HTTP with JSON encoding at `/v1/traces` (feature `otlp-http`); the durable reader needs the feature `iac-reader`. The transport is `PolicedIo` over `TimedHttp`: a literal endpoint address is vetted and used as is, a host name is vetted and bound to the vetted addresses for each request, and a redirect is never followed. The live span queue is bounded and can drop spans under load; those drops are counted. The audit projection sends completed tasks separately, spans appear only after their rows have committed, and the cursor moves only after the collector acknowledges (see Acknowledgement, retry and parking). Retries and restarts can repeat spans with the same deterministic span IDs, so projected spans are at-least-once. The endpoint is operator configuration (`MAOS_OTLP_ENDPOINT`; set but empty or whitespace counts as unset) and operator-trusted. No `OTEL_*` environment variable is read. Run a trusted collector and monitor export errors, drops, gaps, lapses and parked batches.
