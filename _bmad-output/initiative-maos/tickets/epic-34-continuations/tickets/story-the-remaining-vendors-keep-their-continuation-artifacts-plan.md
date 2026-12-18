---
title: 'The remaining vendors keep their continuation artifacts'
type: feature
ticket: 2
created: '2026-12-18'
status: in-progress
baseline_revision: '10d0b482815ae1c032c03c4932bb3e924d52af1a'
route: full
route_source: auto
risk: medium
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context:
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/openai-responses-continuation-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/gemini-signed-parts-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/kimi-assistant-message-continuation-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/anthropic-tool-turn-wire-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/tickets/story-the-first-tool-turn-keeps-its-continuation-state-plan.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations.md
warnings: [oversized]
deferred: []
---

<intent-contract>

## Intent

**Problem:** Only Anthropic can carry the opaque state of a tool turn. OpenAI Responses output items, Gemini signed parts and Kimi assistant messages have nowhere to live between the call and its resumption, so a MAOS-native consumer cannot complete a tool turn on them, and Ollama has no admitted artifact kind.

**Approach:** Extend the accepted first-turn contract: each vendor keeps the reply's own artifact bytes in memory beside the prompt, bound to the same host-authenticated context, and sends them back unchanged with matched results. Shared binding, vetting, staging and limits move to one module the four vendors use; Ollama refuses any continuation. Zero kernel source growth.

## Boundaries & Constraints

**Always:** Kernel source and baseline untouched; artifact bytes never in the prompt, errors, journals, attribution frames, logs, `Debug` or replay evidence (only kind, digest, byte length); every refusal precedes budget reservation and transport (guard order prepare, `check_intent`, reserve) on every driver path and on cassette and fixture replay providers; default non-continuation bytes of every vendor identical to their goldens; artifact bytes are the reply's own slice, re-embedded unchanged; a returned model that is not the requested one mints no handle; synthetic fixtures are labeled not vendor captures; a vendor fact in a driver or profile cites its note row.

**Never:** Kernel edits or exceptions, new dependency/feature/WIT/CI, live calls or spend, streaming, a second tool round, cassette recording or schema change, committed cassette or Spirit archive edits, Butler adoption, cross-vendor conversion, forced tool choice, a vendor failure status or account guarantee the notes do not establish.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Function turn per vendor | documented-shape reply with calls | `ToolUse{calls, held}`; resumed request sends the raw artifact then one matched result per call | none |
| Reply cannot be kept whole | unknown item or part, missing id, missing required signature, interleaving, over-limit count or size, duplicate id, capped or incomplete reply | `Refused(Malformed or OutputCapped)` with usage kept | typed error, no handle |
| Second round | resumed reply asks for tools again | `Refused(ToolLoop)` | tracer reports no completion |
| Binding change | principal, task, pid, generation, prefix, system, ordered tools, provider, endpoint, model, resolved thinking or version differs | artifact dropped, `Dropped(BindingMismatch)` | refusal before reservation and POST |
| Unsupported surface | other Kimi pin, non-strict OpenAI tool schema, Vertex Gemini endpoint, Ollama, any system prompt on these three wires | typed refusal | zero POSTs |
| Wrong served model | reply names another or no model | `Refused(ReturnedModel*)`, usage kept, no handle, no model in a frame | fixed classification |
| Replay stand-in | held made from evidence only | refused by every live driver and replay provider | before reservation and transport |

</intent-contract>

## Code Map

- `crates/maos-domain/src/ports/continuation.rs` -- three more `ContinuationKind` variants; no other domain change.
- `crates/maos-providers/src/tool_turn.rs` (new) -- shared binding digest, vetting of owner/generation/tools/results, refusal publishing, raw member scanner, staged outcome; `anthropic_tool_turn.rs` becomes the Anthropic wire only.
- `crates/maos-providers/src/{openai,gemini,ollama,fixture_replay}.rs` plus new `openai_tool_turn.rs`, `gemini_tool_turn.rs`, `kimi_tool_turn.rs` -- per-vendor vetting, projection, reply reading; per-driver refusals.
- `crates/maos-providers/src/request_plan.rs` -- the runtime continuation capability table compared with the profile.
- `crates/maos-bin/src/{cassette_replay,continuation_replay,continuation_tracer,budget_control}.rs` -- already vendor-neutral; read only unless a test proves otherwise.
- `xtask/model-profiles.toml` and the steward files -- the `gpt-sol` family declares `continuation = "opaque-items"`, with note rows, retrieval date and delegated decision rows; golden and baseline regenerate through the steward.
- Tests and fixtures: `crates/maos-providers/tests/continuation_s8.rs` and `continuation_s8/`, `tests/fixtures/continuation/{openai,gemini,kimi}/`, the 34.2 before-goldens; `crates/maos-bin/tests/{continuation_isolation_s8,continuation_replay_s8,request_plan_parity_31_4,operator_plane_24/budgets_24_6,cohort_daemon_smoke_13_5c}.rs`.
- Do not touch: `crates/maos-kernel-core`, `xtask/kernel-core-baseline.toml`, committed cassettes, Spirit archives, the 31.4/33.1/33.2/33.3/34.1 goldens.

## Tasks & Acceptance

**Execution:**
- [ ] Plan, evidence inventory and measured baseline committed before any fixture or production edit
- [ ] Before-goldens of every admitted default body (OpenAI Responses and Chat, Kimi, Gemini, Ollama) captured on the unchanged tree, SHA-pinned, committed
- [ ] Anthropic regression cases (redacted and absent thinking, parallel calls, second round) and shared module extraction
- [ ] OpenAI Responses vendor
- [ ] Gemini Developer vendor
- [ ] Kimi vendor and Ollama refusal
- [ ] Cross-vendor isolation, replay, guard order, secrecy, parity (capability table against the profile), steward decision rows
- [ ] Planted reds, whole suites against the build-start HEAD, kernel proof, verify registration

**Acceptance Criteria:**
- Given the story's nine criteria, when the verify commands and whole suites run, then every filter executes at least one test, no red is new against the build-start HEAD, and the kernel diff is empty.

## Implementation Notes

No subagent tool exists in this run: implementation and review lenses are run sequentially by the builder.

Measured at build start (HEAD `10d0b482815ae1c032c03c4932bb3e924d52af1a`, `check-kernel-baseline` measured PASSED at 29349 lines, 89 files, pinned 29349): the whole suites of the baseline block below.

### Evidence inventory (before any fixture or production edit)

Notes: OpenAI = `evidence/openai-responses-continuation-2026-12-18.md` (+ epic 33 `openai-responses-wire-2026-12-18.md`); Gemini = `evidence/gemini-signed-parts-2026-12-18.md`; Kimi = `evidence/kimi-assistant-message-continuation-2026-12-18.md`; Anthropic = `evidence/anthropic-tool-turn-wire-2026-12-18.md`. All retrieved 2026-12-18. Nothing in any note contradicts the story. Sources are quoted in the profile entry or beside the driver fact as `note <vendor> row N`.

**OpenAI** (three Sol pins, REST `POST /v1/responses`, non-streaming)

| Note item | Reflected as |
|---|---|
| Row 1 function schema and choice | tool = `type:function`, `name`, `description`, `parameters`, `strict:true`; `tool_choice:"auto"`; only a schema in the strict form (object, every property required, `additionalProperties:false`, documented JSON Schema types) is admitted, anything else is refused before POST |
| Row 2 items, encrypted reasoning | the `output` array kept as the reply's own bytes; `reasoning`, `function_call`, `message` items read, anything else malformed; `include:["reasoning.encrypted_content"]` sent as the guide documents; no reasoning item required |
| Row 3 replay, order, matching | `input` = the original user item, then the output items unchanged in order, then one `function_call_output` per `call_id` in call order |
| Row 4 `previous_response_id`, `store:false` | `store:false`, no ID chaining, no WebSocket; no claim about HTTP ID chains (Not found 2) |
| Row 5 switches and removals | whole binding compared (model, effort, tools, prefix, principal, task); a local stricter policy, no 6.2 claim, no key-scope claim (Not found 3) |
| Row 6 parallel calls | bounded at 8, results in the reply's call order, set-based duplicate-id refusal; ordering beyond the documented example not asserted |
| Row 7 size and count | local 64 items, 8 calls, 16 KiB per call, 1 MiB artifact, 32 KiB per result, 256 KiB all results; labeled local, not vendor limits (Not found 4) |
| Details: strict | strict form only; no HTTP code claimed for strict rejection |
| Details: encrypted payload | complete item bytes preserved, never a summary; reasoning optional |
| Details: availability, switches, HTTP state, parallelism | no `all_turns` assumption; family or downgrade removal is not turned into a vendor claim; full-history HTTP is the only route; no result order beyond call order |
| Not found 1, 5 | no vendor error status invented for any violation; the three pins are never assumed pairwise compatible (a pin change is a binding mismatch) |
| Not found: system prompt | no row documents where a system prompt goes; a continuation carrying one is refused (`malformed`) before transport |
| Epic 33 row "Single user prompt" | `input:[{"role":"user","content":<prompt>}]` is the documented list form |
| Epic 33 row `store:false`, output cap minimum 16, effort values | unchanged resolution of the existing Responses dialect |

**Gemini** (`gemini-3.5-flash-lite`, Developer v1beta `generateContent`)

| Note item | Reflected as |
|---|---|
| Row 1 declarations and choice | `tools:[{functionDeclarations:[{name,description,parameters}]}]`, `toolConfig.functionCallingConfig.mode = "AUTO"`; `parameters` limited to the documented object schema keys, others refused before POST |
| Row 2 parts, ids, signatures | candidate `content` kept as the reply's own bytes; parts read: `text` (optionally `thought`), `functionCall` with `name`, `args` object, `id`, optional `thoughtSignature`; every function call needs an id |
| Row 3 round trip, role, order | request = original user content, the model content unchanged, one `user` content of `functionResponse` parts matching each call id and name in order; the first `functionCall` part must carry a non-empty signature; calls contiguous (no text or other part between calls) |
| Row 4 thinking configuration | no `thinkingConfig` sent; the resolved thinking state is a binding component |
| Row 5 changes (Vertex) | not applied to Developer; local stricter binding labeled a local policy |
| Row 6 usage | existing billed-output computation reused |
| Row 7 account binding (Vertex) | none claimed; the driver credential generation is a local binding |
| Details: position and validation | signature on the first call of the step only; a final signature kept in the raw bytes when returned, never required |
| Details: role, matching, order | `user` role; interleaving refused locally, no status claimed beyond what the note quotes |
| Details: prefilled turns | the continuation ends with the user content |
| Not found 1 | signature never decoded or inspected beyond "non-empty string" |
| Not found 2, 3 | no key-rotation, account or cross-model rule claimed; a Vertex-style endpoint is refused |
| Not found: system instruction | no row documents `systemInstruction` for a tool turn; a system prompt is refused (`malformed`) before transport |

**Kimi** (`kimi-k3.1-pro`, Moonshot non-streaming Chat Completions)

| Note item | Reflected as |
|---|---|
| Row 1 tools and choices | `tools:[{type:function,function:{name,description,parameters}}]`, `tool_choice:"auto"` only (forced named tool is documented as 400 with thinking, never sent) |
| Row 2 message and finish reason | `choices[0].message` kept as the reply's own bytes; `content` and `reasoning_content` nullable or absent; tool calls need id, `type:function`, name, string arguments; `finish_reason` `tool_calls`, `stop`, `length` |
| Row 3 continuation | request = user message, the assistant message unchanged, one `role:tool` message per call with the matching `tool_call_id`, in call order |
| Row 4 preserved thinking, length | the message is sent as-is including reasoning; `length` is a capped reply, never a completed turn; no `max_tokens` recommendation applied |
| Row 5 usage | existing usage reading reused |
| Row 6 account/key | context cache only: not evidence for assistant artifacts, none claimed |
| Details | content may be non-empty on a tool call; no assumption reasoning always occurs; model-switch validity not established, so any model other than the pin is refused |
| Ollama profile note | the declared `llama3.1:8b` has no admitted artifact kind: any continuation is refused (`provider_unsupported`) before transport |
| Not found 1-4 | no status claimed for dropped `reasoning_content`; no cross-model or parameter rule; no account claim; no Ollama thinking requirement |
| Not found: system message | no row documents a system message for K3.1 Pro tool turns; a system prompt is refused (`malformed`) |

**Anthropic** (regression; the 34.1 inventory stands): thinking blocks signed, redacted and absent, parallel calls and the `ToolLoop` refusal are re-exercised on the `2026-10-21` version only; rows 1-6, Details and Not found are reflected as recorded in the first story's plan; no row is extended.

### Baseline

Whole suites at build-start HEAD `10d0b482` (`cargo test --locked --offline --no-fail-fast -p <crate>`, after `cargo build -p maos-bin -p maos-cli`): xtask 1399 passed / 0 failed; maos-providers 258 / 0; maos-domain 426 / 0; maos-bench 161 / 0; maos-eval 131 / 0; maos-bin 2051 passed / 10 failed (the ten tests of the four known red binaries `crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`: `a2a_peer_task_round_trips_through_the_real_installed_spirit`, `admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode`, `fast_t2_crash_then_restart_orders_one_downgrade_after_crash`, `memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal`, `real_cohort_daemon_shares_provider_across_crl_token_and_seal`, `resource_downgrade_append_panic_follows_live_child_observer_installation`, `resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart`, `resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row`, `resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row`, `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`); maos-journey-test 151 / 0.

Before-goldens (captured on the unchanged drivers, committed before any wire change): `crates/maos-providers/tests/fixtures/vendor_default_wire_before_34_2.txt`, 240 default bodies (OpenAI Responses for the three Sol pins and Chat for `gpt-4o-mini`, Kimi, Gemini, Ollama; temperature none/0.0/0.25, effort default/off/low/high, three output caps each), SHA-256 `dbc52d15c9a03dcf28d9c5f9ede15ce67f335758c278ab6a940abd5047287161`. The existing 31.4/33.1/33.2/33.3/34.1 goldens stay as they are.

## Plan Change Log

## Review Triage Log

## Design Notes

One module owns what the four vendors share: the context digest, owner and generation checks, tool-list checks, per-result limits, refusal publication and the staged outcome. A vendor module owns three functions: reading a reply into `(calls, text)` while locating the artifact slice, checking a held artifact against the results, and writing the resumed request with the artifact spliced in. The artifact kind is the only field that differs between vendors in the held type.

## Verification

**Commands:** recorded under `## Auto Run Result` after the last edit.
