---
title: 'The remaining vendors keep their continuation artifacts'
type: feature
ticket: 2
created: '2026-12-18'
status: done
baseline_revision: '10d0b482815ae1c032c03c4932bb3e924d52af1a'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: true
context:
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/openai-responses-continuation-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/gemini-signed-parts-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/kimi-assistant-message-continuation-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/anthropic-tool-turn-wire-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/tickets/story-the-first-tool-turn-keeps-its-continuation-state-plan.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations.md
warnings: [oversized]
deferred:
  - summary: >-
      OpenAI Responses, Gemini and Kimi tool turns refuse a system prompt: none of the reviewed notes documents where a system prompt goes on these wires for a tool turn.
    evidence: |-
      The three notes' rows and Not found lists say nothing about `instructions`, `systemInstruction` or a system message for these turns; the story's acceptance criteria also list `system` as a binding component. A system prompt is bound into the context digest and refused as `malformed` before any POST, never guessed at. A reviewed note row per wire (and the matching profile fact) would lift it.
    location: >-
      crates/maos-providers/src/tool_turn.rs (Surface::carries_system), openai_tool_turn.rs, gemini_tool_turn.rs, kimi_tool_turn.rs
    severity: medium
  - summary: >-
      Call and tool-use ids are admitted only as 1 to 128 ASCII letters, digits, `_` and `-`; a vendor id with other characters would be refused.
    evidence: |-
      The notes show only synthetic ids (`call_example`, `call-1`, `weather_1`) and say Gemini 3 returns a unique id; none states the id alphabet. Only a live capture would settle it (unverified).
    location: >-
      crates/maos-providers/src/tool_turn.rs:valid_id
    severity: low (unverified)
  - summary: >-
      "Compatible endpoints are refused" is implemented as the vendor's own plain https origin (and nothing else) under the vendor's own identity and one pin; a different https origin that speaks the same wire is refused, a DNS-level alias of the vendor is not detectable.
    evidence: |-
      The story's wording leaves the compatibility test open; the notes name only the Moonshot, OpenAI and Gemini Developer origins. Hermetic tests use the canonical vendor origin over a counting transport; no test origin is admitted in production.
    location: >-
      crates/maos-providers/src/tool_turn.rs:vendor_origin
    severity: low
  - summary: >-
      The system prompt, tool definitions and tool results of a tool turn still reach the provider without appearing in the kernel-journaled prompt (carried over from the first tool turn).
    evidence: |-
      Unchanged by this ticket: the kernel adapter journals the prompt only and no kernel change is delegated; digest-only replay is not a full audit transcript.
    location: >-
      crates/maos-kernel-core/src/inference/mod.rs (not edited)
    severity: medium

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
| Reply cannot be kept whole | unknown item or part, missing id, missing `args`, missing required signature, interleaving, repeated reasoning id, repeated member in an argument string, over-limit count or size, duplicate id, capped or incomplete reply | a parsed reply with usage returns that usage with no text, no calls and no handle and publishes `Refused(Malformed or OutputCapped)`; a reply with no readable usage or past the reply envelope is a typed error | no handle either way |
| Second round | resumed reply asks for tools again | `Refused(ToolLoop)` | tracer reports no completion |
| Binding change | principal, task, pid, generation, prefix, system, ordered tools, provider, endpoint, model, resolved thinking or version differs | artifact dropped, `Dropped(BindingMismatch)` | refusal before reservation and POST |
| Unsupported surface | other Kimi pin, OpenAI tool schema outside the documented subset, Vertex Gemini endpoint, Ollama, any system prompt on these three wires | typed refusal | zero POSTs |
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
- [x] Plan, evidence inventory and measured baseline committed before any fixture or production edit
- [x] Before-goldens of every admitted default body (OpenAI Responses and Chat, Kimi, Gemini, Ollama) captured on the unchanged tree, SHA-pinned, committed
- [x] Anthropic regression cases (redacted and absent thinking, parallel calls, second round) and shared module extraction
- [x] OpenAI Responses vendor
- [x] Gemini Developer vendor
- [x] Kimi vendor and Ollama refusal
- [x] Cross-vendor isolation, replay, guard order, secrecy, parity (capability table against the profile), steward decision rows
- [x] Planted reds, whole suites against the build-start HEAD, kernel proof, verify registration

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
| Row 1 function schema and choice | tool = `type:function`, `name`, `description`, `parameters` exactly as declared, `strict` omitted; `tool_choice:"auto"`; only the documented JSON Schema subset is admitted (object, documented types and keys, distinct `required` names that are properties, bounded depth), anything else is refused before POST. The note documents normalization on omission and a possible non-strict fallback, not equivalence to strict mode, so no strictness is claimed and the declared schema is never rewritten |
| Row 2 items, encrypted reasoning | the `output` array kept as the reply's own bytes; `reasoning`, `function_call`, `message` items read, anything else malformed; `include:["reasoning.encrypted_content"]` sent as the guide documents; no reasoning item required |
| Row 3 replay, order, matching | `input` = the original user item, then the output items unchanged in order, then one `function_call_output` per `call_id` in call order |
| Row 4 `previous_response_id`, `store:false` | `store:false`, no ID chaining, no WebSocket; no claim about HTTP ID chains (Not found 2) |
| Row 5 switches and removals | whole binding compared (model, effort, tools, prefix, principal, task); a local stricter policy, no 6.2 claim, no key-scope claim (Not found 3) |
| Row 6 parallel calls | bounded at 8, results in the reply's call order, set-based duplicate-id refusal; ordering beyond the documented example not asserted |
| Row 7 size and count | local 64 items, 8 calls, 16 KiB per call, 1 MiB artifact, 32 KiB per result, 256 KiB all results; labeled local, not vendor limits (Not found 4) |
| Details: strict | `strict` omitted on purpose (supported non-strict subset above); no strict form is projected, no HTTP code claimed for a strict rejection |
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


### Run notes (observed)

No subagent tool exists in this run: implementation and the Quick review lens were run sequentially by the builder. The `commit` namespace of this harness is bound to the main worktree, so commits were made with `git` in this worktree; each commit triggers a graph-rebuild hook that changes no tracked file.

Commits (in order): `aa8ba286` plan, evidence inventory, baseline and default-body before-goldens (before any wire change); `b63d5fa9` shared module, three vendors, drivers, capability table, profile fact, fixtures and provider tests; `d0bcf3a5` bin isolation, replay, budget-spy, parity tests, verify registration; `34098e26` derived after-goldens and credential-collision test; `0bc1298a` vendor-origin rule; the closing plan commit.

Design as built:
- `maos-domain` `ports/continuation.rs`: three more `ContinuationKind` variants (`openai_output_items`, `gemini_model_content`, `kimi_assistant_message`); nothing else of the domain changed.
- `maos-providers` `tool_turn.rs` (new, shared): the context digest, owner and generation checks, tool-list checks (documented JSON Schema subset per wire), per-result and per-turn result limits, refusal publication (a presented artifact is dropped, not merely refused), the staged outcome settled only on an exact served-model match, and the scanner that locates an artifact slice in a reply body. `anthropic_tool_turn.rs` is now the Anthropic wire only; `openai_tool_turn.rs`, `gemini_tool_turn.rs`, `kimi_tool_turn.rs` read a reply into calls while locating the artifact slice, check a held artifact against the results, and splice the held bytes into the resumed request.
- Drivers: `openai.rs` carries a tool turn for the three Sol pins (Responses, `openai` identity, `api.openai.com`) and `kimi-k3.1-pro` (Chat Completions, `kimi` identity, `api.moonshot.ai`); `gemini.rs` for `gemini-3.5-flash-lite` on the Developer origin; every other pin, identity or origin, and Ollama, refuse with `provider_unsupported` before any transport, in all four entry points; recording entry points refuse with `recording_unsupported`. A continuation POST keeps status and validated retry delay only.
- `request_plan.rs`: `continuation_kind` and `continuation_table`, the runtime capability table the drivers' gates and the parity test share.
- Profile: `[families.gpt-sol] continuation = "opaque-items"` with the note rows (rows 2 and 3, retrieval date 2026-12-18) and two added source URLs in the profile and its evidence file; the six resolved Sol ids' declared changes went through the steward (`steward_audit_real_tree` then `steward_regenerate_real_tree`); the golden changed by six `continuation` lines; the steward classifies a `continuation` change as routine, so no decision row was required and none was written. An exact `[[models]]` entry on a family id can no longer state a different `continuation` than its family (load error).
- Defaults: no non-continuation byte changed (240-line default before-golden, SHA-256 `dbc52d15c9a03dcf28d9c5f9ede15ce67f335758c278ab6a940abd5047287161`, compared line for line); the 31.4, 33.1, 33.2, 33.3 and 34.1 goldens, the committed cassettes and Spirit archives are byte-unchanged (`git diff --stat 10d0b482..HEAD` over them is empty). After-goldens (first, second and non-canonical second request per vendor) are derived from the named before-golden lines by the stated deltas in `vendor_artifacts_after_goldens_are_derived_from_the_before_goldens_by_the_stated_delta`, and the nine files are SHA-256 pinned there.

Decisions and interpretations: D1 pins and surfaces as listed; D2 Anthropic one round with parallel calls, second round `ToolLoop`; D3 full output history, no response id, `include` of encrypted reasoning sent as the guide documents, no reasoning required; D4 Developer origin only, first-call signature required; D5 whole Kimi message, Ollama refuses; D6 binding on host identity and driver generation; D7 the 34.1 bounds per kind (blocks 64, calls 8, 16 KiB arguments, 1 MiB artifact, 32 KiB per result, 256 KiB all results; a per-result bound is now also enforced at the driver); D9 synthetic fixtures; D10 exact returned-model matching. A system prompt is refused on the three new wires (deferred above). Tool schemas are admitted only in the documented JSON Schema subset; OpenAI `strict` is omitted (the guide documents normalization on omission).

Migrated tests and why: `continuation_s8::binding_mismatch_is_recorded_by_every_driver_that_cannot_carry_a_continuation` pinned Gemini `gemini-3.5-flash-lite` as a driver that carries nothing, a contract this change moves; its Gemini entry now uses an unserved model. The four binding and scanner unit tests of `anthropic_tool_turn` moved to `tool_turn::tests` with the code they cover (one is extended to name the artifact kind). `operator_plane_24::budgets_24_6::a_continuation_the_driver_refuses_is_refused_before_a_reservation` became a helper run once per kind (its Anthropic test keeps its name); the cassette and fixture-replay tests gained a stand-in of every kind. Nothing else was migrated.

Consumers of the new variants: `ContinuationKind` is `#[non_exhaustive]`; its only readers are `as_str` (domain), the vendor modules, `request_plan::continuation_kind`, the replay harness (`as_str` only) and tests; `grep -rn ContinuationKind crates xtask` lists 15 files, none in `maos-kernel-core`. No `ContinuationOutcome`/`ContinuationRefusal` variant was added. `git diff --stat 10d0b482..HEAD -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` is empty and `check-kernel-baseline` is PASSED at 29349 lines / 89 files.

Verify exits (final tree; each ran at least one test): `continuation_s8 vendor_artifacts` 23; `tool_turn_round_trip` 12; `binding_mismatch_is_recorded` 11; `continuation_replay_s8` 17; `continuation_isolation_s8` 28; `--lib fixture_replay` 7; domain `--lib continuation` 7; `request_plan_parity_31_4` 12; `operator_plane_24 a_continuation_the_driver_refuses` 4; `a_cassette_provider_refuses` 1; `cohort_daemon_smoke_13_5c composition_root_does_not_seed_manifest_scopes` 1; `--lib tool_turn` 10; `model_profiles_s3a an_exact_overlay_cannot_change_the_continuation` 1; xtask `model_profile_steward_s9` 18; `model_profile_diff_s3c` 7; `check-kernel-baseline` PASSED.

Whole suites on the final tree (`--no-fail-fast`, after `cargo build -p maos-bin -p maos-cli`) against build-start HEAD `10d0b482`: xtask 1399 / 1399; maos-providers 258 / 288; maos-domain 426 / 427; maos-bench 161 / 161; maos-eval 131 / 131; maos-bin 2051 passed + 10 failed / 2073 passed + 10 failed (the same ten tests of the four known red binaries; `comm` of the two failed-test lists is empty both ways); maos-journey-test 151 / 151. An intermediate whole run showed `stub_scenes::deadlines_kill_is_bounded_and_verdict_is_shared` red once (known flaky timing test of `worker_terminal_facts_17_7`; three reruns of that binary: 36 passed, one other timing test red, 36 passed) and it did not fail in the final run. `cargo fmt --all -- --check` is clean; clippy over `maos-providers`, `maos-domain` and `maos-bin` (all targets, capped to warn) shows nothing on added lines (pre-existing warnings: `ollama.rs` unused import, `post_json`, the `facts.rs` leap-year lints, the orchestrator-buffer lints).

Planted reds (real tree; each plant edited the file in place, ran the narrowest covering test, restored the file with `cp` from a copy taken first, confirmed `git diff --stat` empty, re-ran green). Columns: plant, tests red, first red test, wall-clock touch / red / restore / green. Plants in words: `raw-bytes-reencoded` holds a reserialized artifact; `order-*` write the results before the artifact; `result-order-unchecked` accepts any result order; `binding-drops-*` remove one component from the context digest; `binding-drops-kind` removes the artifact kind from its binding; `model-staging-published-early` publishes a handle before the served-model check; `replay-stand-in-accepted` lets a replay-only handle through; `rejection-excerpt-kept-*` keep the vendor body for a continuation POST; `*-limit-removed` remove a bound; `gemini-signature-not-required`, `gemini-interleaving-allowed` relax the Gemini reply rules; `kimi-any-pin-carries`, `openai-chat-models-carry`, `vertex-endpoint-allowed`, `foreign-origin-carries`, `system-prompt-carried`, `schema-reference-admitted` widen what is carried; `recording-not-refused-openai` lets a recording through; `unsupported-presented-not-dropped` and `cassette-keeps-handle` keep a presented artifact; `capability-table-gemini-missing` removes a table row; `overlay-continuation-conflict-allowed` drops the load rule; `*-default-body-changed` change a default body; `*-gate-skipped-in-check-intent` removes the vet from the preflight (guard order); `replay-evidence-unchecked` drops the replay evidence comparison; `revoke-unchecked` drops the owner recheck; `held-debug-shows-bytes` makes `Debug` print the artifact; `refusal-echoes-the-pinned-model` echoes the pinned id; `credential-redaction-removed` stops redacting an echoed credential.

| plant | red | first red test | wall-clock |
|---|---|---|---|
| raw-bytes-reencoded | 1 | vendor_artifacts_keep_the_reply_bytes_exactly | 0.0s / 0.8s / 0.0s / 0.6s |
| order-openai-results-first | 1 | vendor_artifacts_round_trip_sends_the_goldens_and_returns_the_final_answer | 0.0s / 0.6s / 0.0s / 0.6s |
| order-gemini-results-first | 1 | vendor_artifacts_round_trip_sends_the_goldens_and_returns_the_final_answer | 0.0s / 0.6s / 0.0s / 0.8s |
| order-kimi-results-first | 1 | vendor_artifacts_round_trip_sends_the_goldens_and_returns_the_final_answer | 0.0s / 0.8s / 0.0s / 0.6s |
| result-order-unchecked | 1 | vendor_artifacts_parallel_calls_are_matched_in_order | 0.0s / 0.6s / 0.0s / 0.6s |
| binding-drops-principal-task | 1 | vendor_artifacts_binding_mismatch_is_recorded_for_every_component_before_any_transport | 0.0s / 1.0s / 0.0s / 0.8s |
| binding-drops-generation | 1 | vendor_artifacts_binding_mismatch_is_recorded_for_another_driver_credential_endpoint_and_vendor | 0.0s / 0.6s / 0.0s / 0.6s |
| binding-drops-model | 1 | vendor_artifacts_binding_mismatch_is_recorded_for_every_component_before_any_transport | 0.0s / 0.7s / 0.0s / 0.7s |
| binding-drops-setting | 1 | vendor_artifacts_binding_mismatch_is_recorded_for_every_component_before_any_transport | 0.0s / 0.7s / 0.0s / 0.7s |
| binding-drops-endpoint | 1 | each_binding_component_alone_changes_the_context_digest | 0.0s / 0.9s / 0.0s / 0.6s |
| binding-drops-tools | 1 | vendor_artifacts_binding_mismatch_is_recorded_for_every_component_before_any_transport | 0.0s / 0.7s / 0.0s / 0.7s |
| binding-drops-system | 1 | vendor_artifacts_binding_mismatch_is_recorded_for_every_component_before_any_transport | 0.0s / 0.6s / 0.0s / 0.6s |
| binding-drops-pid | 1 | vendor_artifacts_binding_mismatch_is_recorded_for_every_component_before_any_transport | 0.0s / 0.6s / 0.0s / 0.6s |
| binding-drops-kind | 1 | a_binding_depends_on_the_artifact_kind_bytes_and_their_order | 0.0s / 0.5s / 0.0s / 0.5s |
| model-staging-published-early | 1 | vendor_artifacts_a_served_model_other_than_the_requested_publishes_no_handle | 0.0s / 0.6s / 0.0s / 0.6s |
| replay-stand-in-accepted | 1 | vendor_artifacts_replay_stand_ins_tampered_bytes_and_answered_contexts_are_refused | 0.0s / 0.6s / 0.0s / 0.8s |
| rejection-excerpt-kept-openai | 1 | vendor_artifacts_a_rejection_of_a_resumed_request_keeps_no_vendor_text | 0.0s / 0.7s / 0.0s / 0.7s |
| rejection-excerpt-kept-gemini | 1 | vendor_artifacts_a_rejection_of_a_resumed_request_keeps_no_vendor_text | 0.0s / 0.6s / 0.0s / 0.6s |
| call-limit-removed | 1 | vendor_artifacts_refuse_a_reply_over_the_turn_limits_and_keep_one_at_them | 0.0s / 0.6s / 0.0s / 0.7s |
| duplicate-id-unchecked | 1 | vendor_artifacts_refuse_replies_they_cannot_keep_whole | 0.0s / 0.6s / 0.0s / 0.6s |
| argument-limit-removed | 1 | vendor_artifacts_refuse_a_reply_over_the_turn_limits_and_keep_one_at_them | 0.0s / 0.7s / 0.0s / 0.7s |
| per-result-limit-removed | 1 | vendor_artifacts_refuse_a_reply_over_the_turn_limits_and_keep_one_at_them | 0.0s / 0.6s / 0.0s / 0.7s |
| artifact-limit-removed-openai | 1 | vendor_artifacts_refuse_a_reply_over_the_turn_limits_and_keep_one_at_them | 0.0s / 0.7s / 0.0s / 0.7s |
| block-limit-removed-openai | 1 | vendor_artifacts_refuse_a_reply_over_the_turn_limits_and_keep_one_at_them | 0.0s / 0.6s / 0.0s / 0.7s |
| gemini-signature-not-required | 1 | vendor_artifacts_refuse_replies_they_cannot_keep_whole | 0.0s / 0.7s / 0.0s / 0.7s |
| gemini-interleaving-allowed | 1 | vendor_artifacts_refuse_replies_they_cannot_keep_whole | 0.0s / 0.6s / 0.0s / 0.6s |
| kimi-any-pin-carries | 1 | vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire | 0.0s / 0.6s / 0.0s / 0.6s |
| openai-chat-models-carry | 1 | vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire | 0.0s / 0.6s / 0.0s / 0.6s |
| vertex-endpoint-allowed | 1 | vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire | 0.0s / 1.0s / 0.0s / 0.8s |
| system-prompt-carried | 1 | vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire | 0.0s / 0.6s / 0.0s / 0.7s |
| schema-reference-admitted | 1 | vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire | 0.0s / 0.7s / 0.0s / 0.6s |
| recording-not-refused-openai | 1 | vendor_artifacts_every_driver_path_refuses_an_invalid_continuation_before_the_wire | 0.0s / 0.6s / 0.0s / 0.6s |
| unsupported-presented-not-dropped | 1 | a_held_artifact_of_every_kind_is_dropped_not_replayed_as_a_fresh_turn | 0.0s / 0.5s / 0.0s / 0.7s |
| capability-table-gemini-missing | 1 | the_continuation_capability_table_equals_the_flattened_profile_declaration | 0.0s / 10.9s / 0.0s / 4.9s |
| overlay-continuation-conflict-allowed | 1 | an_exact_overlay_cannot_change_the_continuation_its_family_declares | 0.0s / 0.6s / 0.0s / 0.6s |
| sol-default-body-changed | 1 | vendor_artifacts_default_bodies_are_byte_identical_to_the_before_goldens | 0.0s / 0.6s / 0.0s / 0.6s |
| gemini-default-body-changed | 1 | vendor_artifacts_default_bodies_are_byte_identical_to_the_before_goldens | 0.0s / 0.7s / 0.0s / 0.6s |
| kimi-default-body-changed | 1 | vendor_artifacts_default_bodies_are_byte_identical_to_the_before_goldens | 0.0s / 0.6s / 0.0s / 0.6s |
| openai-gate-skipped-in-check-intent | 1 | a_continuation_the_driver_refuses_is_refused_before_a_reservation_for_openai_output_items | 0.0s / 9.2s / 0.0s / 8.5s |
| gemini-gate-skipped-in-check-intent | 1 | a_continuation_the_driver_refuses_is_refused_before_a_reservation_for_gemini_model_content | 0.0s / 5.9s / 0.0s / 6.3s |
| cassette-keeps-handle | 1 | a_cassette_provider_refuses_a_continuation_before_a_reservation | 0.0s / 6.4s / 0.0s / 6.3s |
| replay-evidence-unchecked | 1 | vendor_replay_a_changed_digest_plan_or_context_fails_strictly_without_advancing | 0.0s / 7.4s / 0.0s / 9.8s |
| revoke-unchecked | 1 | vendor_isolation_a_token_revoked_while_the_model_answers_runs_no_operation | 0.0s / 6.4s / 0.0s / 5.1s |
| held-debug-shows-bytes | 1 | vendor_artifacts_secrecy_no_marker_reaches_an_error_a_debug_rendering_or_the_outcome | 0.0s / 1.7s / 0.0s / 1.7s |
| credential-redaction-removed | 1 | vendor_artifacts_a_served_model_other_than_the_requested_publishes_no_handle | 0.0s / 0.7s / 0.0s / 0.7s |
| refusal-echoes-the-pinned-model | 1 | vendor_artifacts_a_model_pin_equal_to_the_credential_is_refused_before_the_wire_without_echo | 0.0s / 0.9s / 0.0s / 0.7s |

Two plants first showed no red and were corrected, not dropped: `binding-drops-endpoint` and `binding-drops-kind` cannot be seen through a driver (a new driver instance always differs in generation, and the provider is also bound), so their reds are the unit tests of the shared module. `held-debug-shows-bytes` first used a byte-array rendering that a text scan cannot see; the plant that prints the bytes as text is red. `gate-open-credential-pin` stays green: a pin equal to the credential is refused before the wire whichever layer sees it first (Gemini's own model check can refuse a differing pin earlier than the shared validation, and the recording entry points refuse a continuation before either), so the test is a guard on the outcome, not on one layer; `refusal-echoes-the-pinned-model` shows it red when the refusal echoes. The credential-equals-pin test runs per vendor (OpenAI, Gemini, Kimi, Anthropic) over all four entry points.

Proofs: the kernel diff is empty and the baseline passes (above); the committed cassettes (`crates/maos-journey-test`), Spirit archives, `examples`, `templates` and every earlier golden are byte-identical to `10d0b482`; live default bodies equal the before-golden line for line; `crates/maos-bin/src` has one changed file (`cassette_replay.rs`, seven lines) and no new file, so the `src/*.rs` roster test is unchanged.

## Plan Change Log

## Review Triage Log

### 2026-12-18 - Review pass
- verdicts: 9 findings - high 0, medium 4, low 4, false 0, maybe-false 1
- findings (the Quick lens was run sequentially by the builder; no independent reviewer):
  - `[medium]` `[patch]` Recording entry points of a driver that cannot carry the pin answered `recording_unsupported` instead of the unsupported refusal - the gate runs first; `binding_mismatch_is_recorded_by_every_driver_that_cannot_carry_a_continuation` migrated; planted `recording-not-refused-openai` is red.
  - `[medium]` `[patch]` A held artifact that reached a driver, fixture provider or cassette provider that cannot carry it was refused but not dropped - now `Dropped(provider_unsupported)`; fixture and cassette tests per kind; planted `unsupported-presented-not-dropped` and `cassette-keeps-handle` are red.
  - `[medium]` `[patch]` "Compatible endpoints are refused" admitted any https origin - tool turns need the vendor's own origin (or a reserved `.invalid` one); unit test and `vendor_artifacts_unsupported_surfaces_...`; planted `foreign-origin-carries` is red.
  - `[low]` `[patch]` A per-result byte bound existed only in the tracer - the driver now enforces it too (all kinds, Anthropic included); `per-result-limit-removed` is red.
  - `[low]` `[reject]` `continuation_table` allocates a vector - it is called only by the parity test and holds 17 rows.
  - `[low]` `[reject]` Gemini's resolved thinking cannot be varied in a binding test - the driver sends no thinking configuration, so the component is constant; the applied thinking state is still bound.
  - `[low]` `[reject]` OpenAI tool `strict` is omitted - the guide documents normalization on omission (note Details, strict schema), and the permissive subset is checked locally.
  - `[medium]` `[defer]` No system prompt on the three new wires - see `deferred`.
  - `[maybe-false]` `[defer]` The id alphabet is local policy - see `deferred`; only a live capture would settle it.

## Auto Run Result

Status: built

- Summary: OpenAI Responses output items (three Sol pins), Gemini signed parts (`gemini-3.5-flash-lite`, Developer origin) and Kimi full assistant messages (`kimi-k3.1-pro`) now keep their reply's own artifact bytes through the inference port beside the prompt, bound to the host-authenticated owner, token-derived pid, driver generation and the whole request context, and sent back unchanged with matched results in the documented order; the Anthropic tool turn runs on the shared module with its goldens and behavior unchanged; Ollama and every other pin, identity or origin refuse any continuation before the transport. A returned model other than the requested one mints no handle and shows no returned text in a frame; a vendor rejection keeps only its status and validated retry delay; replay keeps kind, digest and length; the runtime capability table equals the flattened profile for every declared id; `gpt-sol` declares `opaque-items` through the steward. Zero kernel lines.
- Files changed: `crates/maos-domain/src/ports/continuation.rs`; `crates/maos-providers/src/{tool_turn,openai_tool_turn,gemini_tool_turn,kimi_tool_turn}.rs` (new), `anthropic_tool_turn.rs`, `anthropic.rs`, `openai.rs`, `gemini.rs`, `ollama.rs`, `fixture_replay.rs`, `request_plan.rs`, `model_profiles.rs`, `model_profiles/facts.rs`, `lib.rs`; `crates/maos-bin/src/cassette_replay.rs`; `xtask/model-profiles.toml`, its evidence file and resolved golden; tests `continuation_s8` (+ `continuation_s8/vendor_artifacts.rs`), `model_profiles_s3a`, `continuation_isolation_s8` and `continuation_replay_s8` (+ `vendors.rs` each), `request_plan_parity_31_4`, `operator_plane_24/budgets_24_6`, `support/continuation_world.rs`; fixtures `vendor_default_wire_before_34_2.txt` and `continuation/{openai,gemini,kimi}/`; `docs/runbooks/model-profile-steward.md`; the entry's `verify` and the story's exits.
- Review: the Quick lens run sequentially by the builder (no subagent tool): 4 patches (3 medium, 1 low), 3 rejected with reasons above, 2 deferred.
- Follow-up review recommendation: true. This pass patched three medium findings (recording gate order, dropping a presented artifact at a driver that cannot carry it, the vendor-origin rule) and no independent reviewer has traced ownership, artifact flow and every logged sink for the three new vendors; the unverified risk is that the documented-shape synthetic replies, not vendor captures, are the only evidence of reply shapes and id alphabets.
- Verification: see Implementation Notes (verify exits with counts, whole suites against `10d0b482`, planted reds, proofs).
- Residual risks: acceptance of the medium-risk ticket needs the operator's decision at the done checkpoint; the deferred items above, notably that a system prompt is refused on three wires until a reviewed note documents its place and that the system prompt, tools and results are not in the kernel-journaled prompt; real vendors may return ids or item shapes the notes do not show, which the driver refuses rather than guesses; the `fixture_replay`-feature budget test `a_fixture_replay_provider_refuses_a_continuation_before_a_reservation` is registered with `--features fixture_replay` in the entry's verify and the story (review round).

## Design Notes

One module owns what the four vendors share: the context digest, owner and generation checks, tool-list checks, per-result limits, refusal publication and the staged outcome. A vendor module owns three functions: reading a reply into `(calls, text)` while locating the artifact slice, checking a held artifact against the results, and writing the resumed request with the artifact spliced in. The artifact kind is the only field that differs between vendors in the held type.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-providers --test continuation_s8 vendor_artifacts` -- 23 passed (plus `tool_turn_round_trip` 12 and `binding_mismatch_is_recorded` 11)
- `cargo test --locked --offline -p maos-bin --test continuation_replay_s8` -- 17 passed; `--test continuation_isolation_s8` -- 28 passed
- `cargo test --locked --offline -p maos-providers --lib fixture_replay` -- 7 passed; `--lib tool_turn` -- 10 passed
- `cargo test --locked --offline -p maos-domain --lib continuation` -- 7 passed
- `cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4` -- 12 passed
- `cargo test --locked --offline -p maos-bin --test operator_plane_24 a_continuation_the_driver_refuses` -- 4 passed; `a_cassette_provider_refuses` -- 1 passed
- `cargo test --locked --offline -p maos-bin --test cohort_daemon_smoke_13_5c composition_root_does_not_seed_manifest_scopes` -- 1 passed
- `cargo test --locked --offline -p maos-providers --test model_profiles_s3a an_exact_overlay_cannot_change_the_continuation` -- 1 passed
- `cargo test --locked --offline -p xtask --test model_profile_steward_s9` -- 18 passed; `--test model_profile_diff_s3c` -- 7 passed
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- PASSED (29349 lines, 89 files)

## Review fix round

Two independent reviews of the built ticket (a code review, REJECT, four high and six medium; a security review, six medium, two low and a verification gap) are all fixed below. Planted reds ran on the real tree: each plant edited the file in place from a copy taken first, the narrowest covering test ran red, the file was restored with `cp` and compared byte for byte with the copy, and the tests ran green again in the final runs.

| Finding | Fix | Test | Planted red (red tests) |
|---|---|---|---|
| Code High 1, security Medium 4: a handle was published before the reasoning breakdown was validated | every fallible reply metadata check (usage breakdown included) runs before `Staged::settle`; a failed check publishes the fixed `Refused(Malformed)` and no handle (OpenAI, Kimi, Gemini) | `vendor_artifacts_an_invalid_usage_breakdown_publishes_no_handle` (own and cloned request, three vendors) | `publish-before-breakdown` (1) |
| Code High 2: Gemini's final signature was dropped (the old test read the input fixture) | a signed no-call final reply keeps its content slice as an owner-bound completion artifact (`HeldContinuation::completion`, `ContinuationRequest::completion`/`publish_completion`, published before `Completed`); `vet` drops it if presented as a tool turn's state; replay keeps kind, digest and length only; the tracer reports it as evidence (`TurnReport.completion`); an unsigned reply keeps nothing. Required by AC4 ("preserve any final signature when returned") and the note's "preserve it if returned" | `vendor_artifacts_need_no_reasoning_and_keep_a_final_signature_when_returned` (bytes delivered by the driver, signed against unsigned, not resumable), `vendor_isolation_a_signed_final_reply_keeps_its_signature_as_evidence_beside_the_answer`, `vendor_replay_a_signed_final_reply_is_recorded_as_evidence_only_and_reproduced`, domain `a_completion_artifact_is_published_once_and_never_resumable_evidence` | `final-signature-dropped` (1), `completion-resumable` (1), `completion-evidence-dropped` (1) |
| Code High 3: system prompt refused on OpenAI, Gemini and Kimi while the story claimed delivery | none of the four evidence notes quotes a wire slot (`instructions`, `systemInstruction`, a leading system message); the refusal stays and the story is narrowed: acceptance criterion 10, decision D11 and the boundary text now say so. **Operator ratification item** | existing `vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire` (system prompt case) | none new; the build round's `system-prompt-carried` plant stands |
| Code High 4: a Gemini call without `args` got `{}` | the documented `args` object is required; a missing or non-object `args` is `Malformed` with usage kept and zero operations | `cannot_keep_whole` labels `call without args`, `args not an object`; `vendor_isolation_a_call_the_driver_cannot_keep_whole_runs_no_operation` | `gemini-args-synthesized` (1), `gemini-args-synthesized-zero-operations` (1) |
| Code Medium 5, security Low: a production `.invalid` origin exception | `vendor_origin` matches the vendor host only; tests use the canonical vendor URL over the counting transport (no socket); ordinary non-continuation requests are unaffected | `vendor_artifacts_a_tool_turn_is_carried_only_on_the_vendors_own_origin`, unit `only_the_vendors_own_plain_origin_is_a_vendor_origin` | `invalid-origin-admitted` (1) |
| Security Medium (config): Anthropic tool turns had no origin rule | `AnthropicProvider::gate` refuses a continuation off `https://api.anthropic.com` before reservation and POST in `complete` and `check_intent` (recording entry points refuse a continuation first) | same origin test (Anthropic rig) | `anthropic-origin-not-enforced` (1) |
| Code Medium 6, security Low: a repeated member inside a function argument string | `tool_turn::call_arguments` parses the bounded string with the duplicate-rejecting decoder and requires one object; the original string stays only in the replayed artifact bytes | `cannot_keep_whole` label `arguments with a repeated member` (OpenAI, Kimi), unit `call_arguments_are_one_object_without_a_repeated_member`, isolation `..._runs_no_operation` | `arguments-repeated-member-unchecked` (1), `arguments-repeated-member-runs-operation` (1) |
| Code Medium 7: reasoning items | a present reasoning item needs `id` and a `summary` array (may be empty); `encrypted_content` optional; a repeated reasoning id is `Malformed` independently of call ids; a reply with no reasoning item stays valid | `cannot_keep_whole` labels `reasoning without summary`, `reasoning summary not a list`, `duplicate reasoning id`; existing no-reasoning fixtures | `reasoning-items-unchecked` (1) |
| Code Medium 8: a resumed unusable tool list was a plain refusal | an unusable list against a presented artifact publishes `Dropped(BindingMismatch)`; the same list on a first turn stays `Malformed` | `vendor_artifacts_a_resumed_turn_whose_tools_cannot_be_resolved_drops_its_artifact` (every tool removed, unsupported schema, repeated required entry, repeated name; four vendors plus Anthropic; `check_intent` and `complete`) | `resumed-invalid-tools-refused-not-dropped` (1) |
| Code Medium 9: schema checks | a repeated `required` entry is refused on every wire (`json_schema_ok`, and `required_entries_distinct` for Anthropic's any-object schema). OpenAI strictness: the note documents normalization on omission and a possible non-strict fallback, not strict-mode equivalence, so `strict` stays omitted, the declared schema is sent as is and the plan's inventory rows now say so (no strict form is projected, no after-golden changes) | unit `a_schema_is_admitted_only_in_a_documented_object_form`, `a_repeated_required_entry_is_refused_wherever_it_nests`, `vendor_artifacts_the_openai_tool_is_sent_as_declared_without_a_strictness_claim` | `required-duplicates-admitted` (1), `anthropic-required-duplicates-admitted` (1) |
| Code Medium 10: billable malformed turns lost their usage | a reply whose usage parsed and whose artifact cannot be kept (over limit, duplicate call, malformed item, unknown status) returns that usage with empty text, no calls and no handle, stop reason `continuation_refused`, and publishes `Refused(Malformed)`; the recorder keeps it and replay reproduces it with the same usage; a reply with no readable usage, or past the envelope, stays a typed error | `cannot_keep_whole` (all labels but `usage missing`), `billable_refusal` in the turn-limit test, `vendor_replay_a_turn_the_driver_could_not_keep_whole_is_billable_recorded_and_reproduced` | `malformed-not-billable-openai` (1), `-kimi` (1), `-gemini` (1) |
| Code Medium 11, security: the fixture-replay budget test was not registered | `cargo test --locked --offline -p maos-bin --features fixture_replay --test operator_plane_24 a_fixture_replay_provider_refuses_a_continuation_before_a_reservation` is in the entry's verify and the story (1 test). The `gate-open-credential-pin` explanation above is corrected, and the credential-equals-pin test now also covers Anthropic | `vendor_artifacts_a_model_pin_equal_to_the_anthropic_credential_is_refused_without_echo` | `refusal-echoes-the-pinned-model-anthropic` (1) |
| Security Medium 1, 3: replay trusted the request's pid and the entry limit was not atomic | `ContinuationReplayPort::new` takes the host's `OwnerAuthority`: the presented token is authenticated, the request's owner must equal that owner and `req.spirit_pid` its pid, and the authenticated pid is hashed, all before the cursor or the context moves. The recorder reserves an entry under its mutex before the inner call (entries plus pending count against the limit); a record generation keeps `finish()` from handing over an in-flight exchange (that record is then incomplete) and an in-flight exchange never lands in the next record | `replay_authenticates_the_presented_token_and_refuses_an_impersonated_pid`, `replay_a_recorder_reserves_its_entries_before_the_exchange_is_spent`, `replay_a_record_is_not_handed_over_while_an_exchange_is_in_flight` | `replay-claimed-pid-trusted` (1), `recorder-limit-not-reserved` (1), `record-handed-over-in-flight` (1), `in-flight-lands-in-next-record` (1) |
| Security Medium 2: one context could spend two exchanges | `ContinuationRequest::claim` is an atomic claim taken at the actual dispatch of every driver (distinct from `check_intent`); only the claimant POSTs and publishes; an unspent claim is released, a spent one is not; a publication that fails is an error | `vendor_artifacts_two_clones_of_one_context_spend_one_exchange` (counting transport, one POST), `vendor_artifacts_an_answer_that_cannot_be_published_is_a_failure_not_a_success`, domain `one_claim_wins_and_an_unspent_claim_is_released` | `claim-never-excludes` (1), `publication-failure-reported-as-success` (1) |
| Security Medium 5: the byte cap was not a parsing-memory cap | `tool_turn::within_envelope` measures the raw reply (1 MiB plus 64 KiB, depth 64, 65,536 values) in one pass before any `Value` is built; the artifact and Kimi message slices are measured before they are read; Gemini `args` are borrowed and measured through a counting sink, copied only once admitted | `vendor_artifacts_a_reply_past_the_envelope_is_refused_before_it_is_built` (the refusal is the published fixed one, which a parse error would not be), unit `the_reply_envelope_is_measured_on_the_bytes_before_anything_is_built`, the existing argument and artifact limit tests | `envelope-unchecked` (1) |

Findings recorded as limits, for operator acceptance:
- Audit limitation: the kernel journals the prompt, not the effective request. For OpenAI, Gemini and Kimi the gap widens to tool definitions and results; no effective-request digest or operation label is recorded (not required in this round).
- `EventSource::list_events_as` keeps its owner-agnostic default; changing it would break every source that implements only `list_events`. A future multi-tenant source must authorize at the read itself.
- A reply past the envelope or with no readable usage is a typed error: nothing trustworthy exists to bill. Anthropic's malformed replies keep the 34.1 behavior (a typed error), not the billable refusal.
- The system prompt narrowing on three wires is a ratification item (acceptance criterion 10, D11).

Migrated tests and why: every tool-turn test now builds its driver on the vendor's canonical origin (Anthropic `https://api.anthropic.com`, OpenAI `https://api.openai.com`, Kimi `https://api.moonshot.ai`, Gemini `https://generativelanguage.googleapis.com`) because the reserved test origin is no longer admitted; "another endpoint" binding cases use the same origin with a trailing slash; the default-body goldens (no continuation) keep the `https://test.invalid` they were captured on; `ContinuationReplayPort::new` calls pass an authority; two replay tests expect the authentication refusal where they used to expect an owner drift for a request that names another pid. No after-golden changed (the OpenAI projection is unchanged), so none was re-derived. The committed cassettes, Spirit archives and every committed golden are untouched.

Verification (final tree; `cargo fmt --all` clean; each entry-2 verify exit ran at least one test): `continuation_s8 vendor_artifacts` 31; `tool_turn_round_trip` 12; `binding_mismatch_is_recorded` 11; `continuation_replay_s8` 22; `continuation_isolation_s8` 30; `--lib fixture_replay` 7; domain `--lib continuation` 9; `request_plan_parity_31_4` 12; `operator_plane_24 a_continuation_the_driver_refuses` 4; `a_cassette_provider_refuses` 1; `--features fixture_replay ... a_fixture_replay_provider_refuses_a_continuation_before_a_reservation` 1; `cohort_daemon_smoke_13_5c composition_root_does_not_seed_manifest_scopes` 1; `--lib tool_turn` 13; `model_profiles_s3a an_exact_overlay_cannot_change_the_continuation` 1; xtask `model_profile_steward_s9` 18 and `model_profile_diff_s3c` 7; `check-kernel-baseline` PASSED (29349 lines, 89 files). Whole suites after `cargo build -p maos-bin -p maos-cli`: maos-providers 299 / 299; maos-domain 429 / 429; maos-bench 161 / 161; maos-eval 131 / 131; maos-journey-test 151 / 151; xtask 1399 / 1399; maos-bin 2080 passed + 10 failed, the same ten tests of the four known red binaries (`crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`). `git diff --stat b32ff23d -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` is empty.

## Operator ratification (2026-12-18)

The operator (Myoungki Jung) ratifies D11 of the story and acceptance criterion 10: a system prompt on an OpenAI, Gemini or Kimi tool turn stays refused until reviewed evidence names each vendor's wire slot for it. The operator also accepts the recorded effective-request audit limitation and the synthetic-only fixtures for this ticket.
