---
title: 'The first tool turn keeps its continuation state'
type: feature
ticket: 1
created: '2026-12-18'
status: done
baseline_revision: 'df1f652b0024985ba67d36120cdf7f59725c0298'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: true
context:
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/anthropic-tool-turn-wire-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations.md
warnings: [oversized]
deferred:
  - summary: >-
      The system prompt, the tool definitions and the tool results of a tool turn reach the provider without appearing in the kernel-journaled prompt, which is the question alone.
    evidence: |-
      The kernel adapter journals `req.prompt` only and no kernel change is delegated; the artifact bytes are meant to stay out of that journal, but these three non-opaque inputs are not journaled either. Both independent reviews judged this an intended confidentiality design, not a vulnerability: the frame proves which question was submitted, not the whole outbound request. It is an audit limitation for human acceptance at the done checkpoint; a versioned digest of the effective request with a trusted operation label, never the data itself, would close it if the operator needs that proof.
    location: >-
      crates/maos-kernel-core/src/inference/mod.rs:375 (not edited)
    severity: medium
  - summary: >-
      Only one tool round is supported: a reply that asks for tools again after the results were sent is refused.
    evidence: |-
      The story's tracer completes one tool turn; chaining needs a prefix that includes the earlier artifact and results, which the binding does not yet carry.
    location: >-
      crates/maos-providers/src/anthropic_tool_turn.rs (read_reply, ToolLoop)
    severity: low
---

<intent-contract>

## Intent

**Problem:** The Inference Port takes one prompt string, so no MAOS-native consumer can complete a provider tool turn: the opaque vendor state of the first reply (signed thinking, tool use) has nowhere to live between the two requests.

**Approach:** Carry that state beside the prompt in a host-installed, in-memory continuation context on the request (domain, additive), let only the Anthropic driver project it onto the wire and bind it to its full context, and prove it with a native read-only `list_events` tracer. Zero kernel source growth.

## Boundaries & Constraints

**Always:** Kernel source and baseline untouched; artifact bytes never in the prompt, errors, journals, attribution frames, logs, `Debug` or replay evidence (only kind, digest, byte length); every refusal precedes budget reservation and transport (guard order prepare, `check_intent`, reserve); default request bytes for non-continuation requests byte-identical; fixtures are documented-shape synthetics with placeholder signatures; owner derived by the host from the verified token and the principal and task the root bound to it.

**Never:** Kernel edits or exceptions, new dependency/feature/WIT/CI, live calls, cassette recording or schema change, committed v1/v2 cassette or Spirit archive edits, Butler adoption (a later ticket), streaming, explicit adaptive thinking, forced tool choice, a second tool round, other vendors' continuation kinds (34.2).

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Tool turn | first request with owner, tools; reply `tool_use` | `ToolUse{calls, held}` published; resumed request sends content unchanged, then one result per call | none |
| No thinking | reply has only text and `tool_use` | valid turn | none |
| Tool failure | operation fails | `tool_result` with `is_error: true` | turn still completes |
| Binding change | any of prefix, system, tools (content/order/count), provider, endpoint, model, thinking, version, generation, principal, task, pid differs | artifact dropped, `Dropped(BindingMismatch)` published | typed refusal before reservation and transport |
| Unowned | no authenticated owner, or owner of another token | `Refused(OwnerMissing)` | refusal before transport |
| Malformed results | missing, duplicate, unmatched, reordered | `Refused(ResultMismatch)` | refusal before transport |
| Unsupported reply | unknown block, `tool_use` with `end_turn`, duplicate id | `Refused(Malformed)` | typed error |
| Cut off | `stop_reason: max_tokens` | `Refused(OutputCapped)`, usage kept | tracer reports no completion |
| Second round | resumed reply asks for tools again | `Refused(ToolLoop)` | tracer reports no completion |
| Replay stand-in | held made from evidence only | refused by every live driver | before reservation and transport |
| Other driver | continuation sent to OpenAI, Gemini, Kimi, Ollama, cassette replay or record | `Refused(ProviderUnsupported)` / recording refused | no fresh turn, zero POSTs |

</intent-contract>

## Code Map

- `crates/maos-domain/src/ports/continuation.rs` (new), `ports/inference.rs`, `ports/mod.rs` -- additive request context, owner authority, held artifact, outcome slot; `InferenceRequest::with_continuation`.
- `crates/maos-providers/src/anthropic_tool_turn.rs` (new), `anthropic.rs`, `request_plan.rs`, `provider.rs`, `openai.rs`, `gemini.rs`, `ollama.rs`, `fixture_replay.rs` -- binding, vetting, wire projection, reply reading; per-driver refusal; credential generation minted in `build`.
- `crates/maos-bin/src/continuation_tracer.rs`, `continuation_replay.rs` (new), `budget_control.rs`, `cassette_replay.rs`, `lib.rs` -- tracer with registry-backed owner authority, digest-only replay, continuation bytes in the liability bound, cassette providers refuse continuations.
- Tests/fixtures: `crates/maos-providers/tests/continuation_s8.rs`, `tests/fixtures/continuation/`, `tests/fixtures/anthropic_wire_before_34_1.txt`; `crates/maos-bin/tests/{continuation_isolation_s8,continuation_replay_s8,request_plan_parity_31_4,operator_plane_24/budgets_24_6}.rs`.
- Do not touch: `crates/maos-kernel-core`, `xtask/kernel-core-baseline.toml`, committed cassettes, Spirit archives, the 31.4/33.1/33.2/33.3 goldens.

## Tasks & Acceptance

**Execution:**
- [x] Plan and evidence inventory committed before any fixture or production edit
- [x] Before-goldens of every admitted Anthropic body captured on the unchanged tree, SHA-pinned, committed; synthetic fixtures and byte goldens committed before the cutover
- [x] Domain continuation types; driver binding, projection and reply reading; per-driver refusals
- [x] Tracer, registry authority, digest-only replay, budget liability, cassette providers
- [x] Round-trip, binding, isolation, secrecy, replay and parity tests; verify registration in `tickets.toml`
- [x] Planted reds, whole suites against the build-start baseline, kernel proof

**Acceptance Criteria:**
- Given the story's six criteria, when the verify commands and whole suites run, then every filter executes at least one test, no red is new against the build-start HEAD, and the kernel diff is empty.

## Implementation Notes

No subagent tool exists in this run: implementation and review lenses are run sequentially by the builder.

Evidence inventory (before any fixture or production edit). Note = `evidence/anthropic-tool-turn-wire-2026-12-18.md`; nothing in it contradicts the story.

| Note item | Reflected as |
|---|---|
| Row 1 tools and choice | `tools` (name, description, `input_schema`) and `tool_choice: {"type":"auto"}` only; forced choice never sent |
| Row 2 reply blocks, order | reply content kept whole and in order; `text`, `thinking`, `redacted_thinking`, `tool_use` read, anything else malformed |
| Row 3 continuation, ids, order, failure | assistant content unchanged, then one user message of `tool_result`s first, matched by id and order, `is_error` on failure, same tools |
| Row 4 interleaving, cap, redaction | `redacted_thinking` carried unchanged; `max_tokens` stop is not a completed turn |
| Row 5 setting/model change | whole binding compared; mismatch drops and refuses (local policy, not a vendor claim) |
| Row 6 version header | `anthropic-version: 2026-10-21` (profile), no `temperature`/`top_p`/`top_k` |
| Choice controls | `auto` only; adaptive thinking never added; the tool turn uses 33.3's omitted shape (no `thinking` field) for haiku-5-5, an explicit Off intent still sends `disabled` |
| Preserve, don't reconstruct | artifact bytes from the reply, sent back untouched; changed artifact or order changes the digest and the binding |
| Ordering and errors | results first, immediately after the assistant message; no other message between |
| Thinking can be absent | a reply without thinking is valid |
| Manual interleaving not Haiku 5.5 | no manual `enabled`, no beta header |
| Prefix binding is not a cache hit | binding is a stricter local policy, labeled as such |
| Switching is not always an error | mismatch still refuses (D3); no vendor acceptance claimed |
| Version migration broader than tools | sampling keys stay omitted; nothing else assumed |
| Not found 1-3 | synthetic fixtures labeled not captures; unknown versions refused; no universal invalidation claim |

Scope of the tool turn: exactly the twelve served ids; the parity test compares it with the full resolver for every declared id and boundary spelling. No profile fact is added, so no new source URL is needed.

Baseline at df1f652b (whole suites): xtask 1399, maos-providers 230, maos-domain 420, maos-bench 161, maos-eval 131, maos-bin 2020 passed with 10 failed tests in the four known red binaries, maos-journey-test 151.


Run notes (observed). No subagent tool exists in this run, so the Quick lens was run sequentially by the builder. The git worktree's commit hook rebuilds a graph on each commit; no tracked file changes from it.

Design as built:
- `maos-domain` `ports/continuation.rs` (additive): `ContinuationRequest` installed with `InferenceRequest::with_continuation`, shared by clones, excluded from equality, shown in `Debug` only as present; `HeldContinuation` (bytes readable by the issuing driver, `Debug` shows kind, digest, length, no `Serialize`); `OwnerAuthority` (host resolver from a verified token to principal and task; the request's pid plays no part); `CredentialGeneration` (128 random bits minted per driver instance); `ContinuationOutcome` (`ToolUse`, `Completed`, `Dropped`, `Refused`) with fixed refusal names.
- `maos-providers` `anthropic_tool_turn.rs`: `BindingParts` digest over provider, endpoint, model, resolved thinking and switch, version, generation, principal, task, pid, prompt, system, ordered tools; the held binding adds the artifact's kind, digest and length; `vet` refuses before any transport; `project` writes `system`, `tools`, `tool_choice: auto`, then the held content unchanged and one `tool_result` per call; `read_reply` publishes the outcome. A tool turn omits the single-turn `thinking` switch (the omitted shape), an explicit Off intent still sends `disabled`.
- Every other driver (OpenAI, Gemini, Kimi, Ollama), the fixture replay driver, the cassette record and replay providers and recorded completion refuse a continuation before any transport; the recorded entry points of the Anthropic driver refuse it as unrecordable.
- `maos-bin`: `continuation_tracer.rs` (registry-backed owner authority using `recheck` and the root-bound principal and task only, never the write-target proxy), `continuation_replay.rs` (in-memory, strict, digest-only), continuation bytes counted in the guard's input bound.

The goldens of the new request bodies were revised once, before the cutover was committed, when a re-read of the 33.3 inventory showed the story selects the omitted shape (`O`) for `claude-haiku-5-5`, not the `disabled` switch. The before-goldens of every admitted existing body (325 lines) were not touched.

Baseline at df1f652b and after (whole suites, `--no-fail-fast`): xtask 1399 / 1399; maos-providers 230 / 248; maos-domain 420 / 424; maos-bench 161 / 161; maos-eval 131 / 131; maos-bin 2020 passed, 10 failed / 2040 passed, 10 failed, the same ten failed tests (list saved and diffed empty against the baseline list), all in the four known red binaries `crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c` and `wasm_skill_authoring_20_8`; maos-journey-test 151 / 151. The first whole maos-bin run after the change showed 21 extra reds: `operator_plane_24` ran against a `maosctl` older than the changed domain crate (rebuilt, 103 passed) and `cohort_daemon_smoke_13_5c` counts the `src/*.rs` roster (migrated, below); neither is a product defect.

Verify exits (each ran at least one test): `continuation_s8 tool_turn_round_trip` 7; `continuation_s8 binding_mismatch_is_recorded` 7; `continuation_replay_s8` 6; `continuation_isolation_s8` 12; `-p maos-providers --lib anthropic_tool_turn` 3; `--lib fixture_replay` 5; `-p maos-domain --lib continuation` 4; `request_plan_parity_31_4` 10; `operator_plane_24 a_continuation_the_driver_refuses` 1; `check-kernel-baseline` PASSED (29349 lines, 89 files, pinned 29349).

Migrated tests and why: `cohort_daemon_smoke_13_5c::composition_root_does_not_seed_manifest_scopes` counts every `maos-bin/src/*.rs` file, so the roster gained `continuation_tracer.rs` and `continuation_replay.rs` (81 to 83). Nothing else was migrated; no existing assertion pinned a contract this change moves.

Planted reds (real tree; each plant copied the file aside, edited in place, ran the narrow test, restored with `cp`, confirmed `git diff --stat` empty and the green re-run; columns: plant, red tests, touch / red / restore / green wall-clock, first red test):

| plant | red | wall-clock | first red |
|---|---|---|---|
| order | 3 | 0.0s / 1.1s / 0.0s / 0.5s | tool_turn_round_trip_a_failed_operation_is_an_error_result |
| binding-system | 1 | 0.0s / 0.5s / 0.0s / 0.5s | binding_mismatch_is_recorded_for_every_component_before_any_transport |
| binding-principal-task | 1 | 0.0s / 9.4s / 0.0s / 8.0s | isolation_another_principal_or_task_cannot_use_the_state |
| binding-generation | 1 | 0.0s / 5.5s / 0.0s / 5.4s | isolation_a_credential_reload_with_a_colliding_fingerprint_cannot_use_the_state |
| replay-only-accepted | 1 | 0.0s / 6.4s / 0.0s / 7.6s | replay_only_stand_ins_are_refused_by_every_live_path_before_the_wire |
| debug-derive-held | 1 | 0.0s / 10.6s / 0.0s / 8.2s | secrecy_the_artifact_reaches_no_sink_but_the_wire |
| tracer-prompt-leak | 1 | 0.0s / 4.9s / 0.0s / 4.4s | secrecy_the_artifact_reaches_no_sink_but_the_wire |
| default-body-changed | 1 | 0.0s / 1.4s / 0.0s / 0.5s | tool_turn_round_trip_leaves_every_request_without_a_continuation_byte_identical |
| thinking-switch-sent | 4 | 0.0s / 0.5s / 0.0s / 0.5s | tool_turn_round_trip_keeps_the_model_thinking_unless_off_is_asked |
| guard-order | 1 | 0.0s / 5.8s / 0.0s / 4.9s | budgets_24_6::a_continuation_the_driver_refuses_is_refused_before_a_reservation |
| liability-prompt-only | 1 | 0.0s / 4.9s / 0.0s / 5.1s | budgets_24_6::a_continuation_the_driver_refuses_is_refused_before_a_reservation |
| other-driver-carries | 1 | 0.0s / 0.7s / 0.0s / 0.5s | binding_mismatch_is_recorded_by_every_driver_that_cannot_carry_a_continuation |
| cassette-records | 1 | 0.0s / 6.8s / 0.0s / 6.3s | a_cassette_cannot_record_or_replay_a_continuation_and_stays_untouched |
| replay-cursor-advances | 1 | 0.0s / 5.9s / 0.0s / 4.9s | replay_a_changed_digest_or_bound_plan_fails_strictly_without_advancing |
| owner-token-unchecked | 1 | 0.0s / 0.6s / 0.0s / 0.5s | binding_mismatch_is_recorded_without_an_authenticated_owner_of_this_request |

Plants in words: `order` reverses the held content on the wire; `binding-system` drops the system prompt from the digest; `binding-principal-task` drops principal and task; `binding-generation` drops the credential generation; `replay-only-accepted` lets a stand-in past the replay check; `debug-derive-held` makes `Debug` print the artifact; `tracer-prompt-leak` appends the artifact to the resumed prompt; `default-body-changed` adds `tool_choice` to every body; `thinking-switch-sent` sends the single-turn switch on a tool turn; `guard-order` drops `check_intent` from the guard (reservation before refusal); `liability-prompt-only` counts only the prompt; `other-driver-carries` lets Ollama run a continuation; `cassette-records` lets the record provider forward one; `replay-cursor-advances` advances the cursor on drift; `owner-token-unchecked` accepts an owner of another token. One mutation per criterion was the default; the extras each have no other test that falsifies the named bug (15 plants, all red, all restored). `tracer-prompt-leak` is red because the changed prompt breaks the binding, which is the intended protection; the journal scan itself is proven sensitive by `secrecy_the_journal_scan_sees_a_marker_in_the_logged_prompt`.

Proofs: `git diff --stat df1f652b..HEAD -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` is empty; `check-kernel-baseline` PASSED; `git diff --stat df1f652b..HEAD` over `anthropic_wire_goldens_31_4.txt`, `anthropic_wire_before_33_3.txt`, `anthropic_wire_after_33_3.txt`, `kimi_chat_bodies`, `openai_wire_before_33_1.txt`, `openai_wire_after_33_1.txt`, `crates/maos-journey-test`, `spirits`, `examples`, `templates`, `xtask` is empty (committed cassettes, Spirit archives, v2 plan digests and prior goldens are byte-unchanged); live default bodies equal `anthropic_wire_before_34_1.txt` line for line (324 cases, SHA-256 `6a37d36703c2519b7a97aafea8deff34c67b361bbd84461b9d35807dd6f6db66` pinned in the test) and that capture equals the 33.3 after-set data lines; rustfmt `--check` clean for maos-domain, maos-providers, maos-bin, xtask; clippy on the touched crates (lints capped to warnings) shows nothing on added lines (the `ollama.rs:11` import and `budget_control.rs:52,98` warnings are in the baseline).

Consumers of new types: `ContinuationOutcome` and `ContinuationRefusal` are new and non-exhaustive, read only by the tracer (wildcard arm), the replay harness (wildcard arm) and tests; `Applied`, `Degradation`, `UnrecordedWhy` and the cassette schemas gained nothing, so no existing consumer match changed. Zero-kernel: no kernel match arm was added; refusals reach the kernel as `ProviderError::Serde` with fixed text.

## Plan Change Log

## Review Triage Log

### 2026-12-18 - Review pass
- verdicts: 7 findings - high 1, medium 3, low 2, false 0, maybe-false 1
- findings:
  - `[high]` `[patch]` The first tool turn sent the single-turn `disabled` switch for `claude-haiku-5-5`, but the story selects the omitted-thinking shape so signed thinking can occur - a tool turn now omits the switch (explicit Off still sends it); fixtures, goldens and a shape test updated; planted `thinking-switch-sent` is red.
  - `[medium]` `[patch]` Fallback-chain coverage had only the unsupported-driver case - added `isolation_a_mismatch_in_a_fallback_chain_is_refused_once_and_never_retried`.
  - `[medium]` `[patch]` The colliding-fingerprint proof used identical credential bytes only - added a rotated credential forced to the same fingerprint, refused all the same.
  - `[medium]` `[patch]` The secrecy test did not run the whole tracer turn or prove its journal scan can see a marker - added both.
  - `[low]` `[reject]` `input_bytes` renders each tool schema to a string on every admission - tools are bounded (128) and small; caching would add state for no observed cost.
  - `[low]` `[reject]` `HeldContinuation::bytes` is public - the issuing driver in another crate must read it; the type has no `Serialize` and a redacted `Debug`, and the secrecy test plants a leak through it (`debug-derive-held`) and is red.
  - `[maybe-false]` `[defer]` Artifact bytes are re-serialized from parsed JSON - see `deferred`; only a live capture would settle it.

## Design Notes

The continuation context rides beside the prompt, shared by clones, with a once-set outcome slot the driver answers in, like the model-observation slot. A refused call publishes `Dropped`/`Refused` there instead of fabricating a model observation; the error envelope carries one fixed sanitized message and no new kernel match arm is needed. One tool round only: a second request for tools is refused.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-providers --test continuation_s8 tool_turn_round_trip` -- 7 passed
- `cargo test --locked --offline -p maos-providers --test continuation_s8 binding_mismatch_is_recorded` -- 7 passed
- `cargo test --locked --offline -p maos-bin --test continuation_replay_s8` -- 6 passed
- `cargo test --locked --offline -p maos-bin --test continuation_isolation_s8` -- 12 passed
- `cargo test --locked --offline -p maos-providers --lib anthropic_tool_turn` -- 3 passed; `--lib fixture_replay` -- 5 passed
- `cargo test --locked --offline -p maos-domain --lib continuation` -- 4 passed
- `cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4` -- 10 passed
- `cargo test --locked --offline -p maos-bin --test operator_plane_24 a_continuation_the_driver_refuses` -- 1 passed
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- PASSED

## Auto Run Result

Status: built

- Summary: A native read-only `list_events` tracer completes an Anthropic client-tool turn through `InferencePort::complete`: the first reply's opaque content (signed and redacted thinking, text, tool use) is held in memory beside the prompt, bound to its whole context (prefix, system, ordered tools, provider, endpoint, model, resolved thinking, version, driver credential generation, authenticated principal, task and pid), and sent back unchanged and in order with one matched result per call. Any difference drops the artifact and refuses the dependent turn before the budget reservation and the transport; replay keeps only kind, digest and length; every other driver, cassette recorder and replayer refuses a continuation. Zero kernel lines.
- Files changed: `crates/maos-domain/src/ports/{continuation,inference,mod}.rs`; `crates/maos-providers/src/{anthropic,anthropic_tool_turn,openai,gemini,ollama,fixture_replay,lib}.rs`; `crates/maos-bin/src/{continuation_tracer,continuation_replay,budget_control,cassette_replay,lib}.rs`; tests `continuation_s8`, `continuation_isolation_s8`, `continuation_replay_s8`, `request_plan_parity_31_4`, `operator_plane_24/budgets_24_6`, `cohort_daemon_smoke_13_5c`, shared `support/continuation_world.rs`; fixtures `anthropic_wire_before_34_1.txt` and `fixtures/continuation/`; the ticket entry's `verify` and the story's exits.
- Review: Quick lens run sequentially by the builder (no subagent tool): 4 patched (1 high, 3 medium), 3 deferred or recorded, 2 rejected (reasons above).
- Follow-up review recommendation: true. This pass patched one high (the omitted-thinking shape) and three medium findings, and no independent reviewer has traced authenticated ownership, artifact flow and the logged outputs; the unverified risk is that the synthetic fixtures, not a vendor capture, are the only evidence of the reply shapes.
- Verification: see Implementation Notes (verify exits with counts, whole suites against the build-start HEAD, 15 planted reds, kernel and byte proofs).
- Residual risks: the done checkpoint needs the operator's acceptance after an independent trace (hard `done_checkpoint`, `hitl`); the three deferred items above, notably that the system prompt, tools and tool results are not in the kernel-journaled prompt; `stub_scenes::deadlines_kill_is_bounded_and_verdict_is_shared` did not fail in either whole run.

## Review fix round

Two independent reviews (code correctness, security) of the built ticket are applied; the frontmatter status stays `built`. This section supersedes the design text above where they differ: the held artifact is the reply's own `content` bytes (the "re-serialized" deferral is resolved and removed), and the tracer takes no pid.

Decisions:
- **Raw content, no new dependency.** `serde_json`'s `raw_value` feature is not enabled for `maos-providers`, and no manifest change is delegated. The artifact is the `content` slice of the reply body itself, located by a scanner over the already validated body (valid JSON, no repeated member, so the member is unique), checked equal to the parse of that member, hashed and embedded as the original bytes. The parsed view serves dispatch only; an integer past `u64` therefore reaches dispatch rounded and the vendor unchanged. The request body is written member by member from the serializer, with only the held bytes spliced into the assistant message.
- **Vendor error text.** A continuation request keeps the status and the validated retry delay of a rejection; the body is a fixed text.
- **Served model.** The outcome of an exchange is staged and published only when the served model equals the requested one. Otherwise a fixed refusal (`returned_model_missing` / `returned_model_mismatch`) is published with no handle, the response keeps its usage and names no model, and the attribution frame gains a fixed `continuation_model` classification (only for such an exchange) beside the trusted requested model.
- **Replay.** A recording is released only to the owner, provider and pid it was recorded for (digest-bound); a recorder holds at most the two exchanges of one tool round with bounded retained text, marks itself incomplete rather than quietly short, and hands its record over by value.
- **Audit limitation (for human acceptance).** The system prompt, tool definitions and tool results still reach the vendor without appearing in the kernel-journaled prompt; see `deferred`.

Findings (code = `ReviewBuild341b`, sec = `SecReview341b`); every planted red was applied to the real tree, ran red, and was restored with `cp` (a final byte comparison of every modified file against the pre-plant state matched):

| Finding | Fix | Test (first red) | Planted red |
|---|---|---|---|
| code 1, sec High: vendor rejection excerpt | `Rejection::StatusOnly` on every continuation POST; fixed body | `continuation_s8::tool_turn_round_trip_a_rejection_of_a_resumed_request_keeps_no_vendor_text` (second POST, canaries in system, tool input, result, signature; 400/429/529; control keeps the excerpt without a continuation) | `excerpt-kept` |
| code 2, sec Medium: rejected model mints a handle | `Staged` outcome, published by `settle` after exact model check | `..._a_served_model_other_than_the_requested_publishes_no_handle` | `handle-before-model-check` |
| sec Medium: returned model in the frame | response model emptied on mismatch; `continuation_model` classification in the attribution frame | `isolation_a_returned_model_reaches_no_frame_and_mints_no_handle` | `returned-model-kept`, `classification-dropped` |
| code 3, sec Medium: cassette preflight | `check_intent` on both cassette providers and the fixture replay provider | `budgets_24_6::a_cassette_provider_refuses_a_continuation_before_a_reservation` (one admission survives, ledger, spend, transport, cursor unchanged); `fixture_replay::..._refused_at_preflight...` | `cassette-replay-preflight`, `cassette-record-preflight`, `fixture-preflight` |
| code 4, sec Medium: pid | tracer pid is the token's; admission requires `req.spirit_pid == owner pid` | `isolation_the_pid_of_a_tool_turn_is_the_tokens...`, `binding_mismatch_is_recorded_for_an_answered_context_and_a_foreign_pid` | `pid-not-the-tokens`, `admission-pid-unchecked` |
| code 5, sec Low: raw content | raw slice held, hashed and sent; encode splices it | `tool_turn_round_trip_keeps_the_reply_content_bytes_exactly` (whitespace, member order, `\u` escapes, `18446744073709551617`; request byte golden); scanner and encode unit tests | `content-reencoded`, `wire-content-reencoded` |
| code 6 | `unresolved` drop for model, thinking and owner components of a resumed request | `binding_mismatch_is_recorded_when_a_resumed_binding_component_cannot_resolve`, `..._without_an_authenticated_owner...` (presented handle is `Dropped(OwnerMissing)`) | `unresolved-no-drop`, `owner-missing-refused` |
| code 7 | recorder records `OutputCapped` / `ToolLoop`; replay reproduces them; unknown outcomes mark the record incomplete | `replay_a_refused_but_billable_exchange_is_recorded_and_reproduced` | `refused-exchange-skipped` |
| code 8 | replay and the live driver refuse an already-answered context without advancing | `replay_never_advances_for_an_outcome_that_was_not_delivered`, `..._for_an_answered_context...` | `cursor-advances-undelivered`, `answered-context-sent-again` |
| code 9, sec Low: size arithmetic, drop masked | `input_bytes` saturating, ids and structure counted; `resolve`/`bound` split, driver judges a continuation first | domain `input_bytes_never_wraps_and_counts_every_wire_text` (stand-in `usize::MAX`); `budgets_24_6::a_continuation_the_driver_refuses...` (extreme and oversized stand-ins are dropped as replay-only, not `budget_liability`) | `input-ids-uncounted`, `input-sum-wraps`, `liability-masks-drop` |
| code 10 | primary fixture has an empty `thinking` string; visible thinking kept as a labeled stress pair; goldens derived by the stated replacement and SHA-pinned | `tool_turn_round_trip_the_selected_model_fixture_shows_no_thinking_text` | `selected-model-fixture-visible` |
| code 11 | secrecy scan keeps the actual first response; a second marker in a tool-call argument; call, results, tools and spec `Debug` scanned | `secrecy_the_artifact_reaches_no_sink_but_the_wire` | `call-debug-derived`, `first-response-leak` |
| code 12 | roster chronology removed; roster test and the new cassette test registered in `tickets.toml` and the story | `cohort_daemon_smoke_13_5c::composition_root_does_not_seed_manifest_scopes` | `roster-scans-the-tracer` |
| sec High: amplification | limits on blocks (64), calls (8), argument bytes (16 KiB), reply content (1 MiB), result bytes (32 KiB each, 256 KiB per turn); whole reply refused before any operation; set-based id check | `tool_turn_round_trip_refuses_a_reply_over_the_turn_limits_before_any_call`, `tracer_refuses_a_reply_that_asks_for_too_many_operations_before_running_any`, `tracer_tells_the_model_an_oversized_result_failed...` | `call-limit-removed`, `block-limit-removed`, `argument-limit-removed`, `result-limit-removed`, `result-size-unbounded` |
| sec Medium: revoke-recheck | owner re-authenticated before every operation and before the second request; owner handed to `EventSource::list_events_as` | `isolation_a_token_revoked_while_the_model_answers_runs_no_operation`, `isolation_the_owner_is_checked_before_each_operation_and_handed_to_the_source` | `revoke-unchecked`, `source-not-told-owner` |
| sec Medium: `Debug` and labels | manual redacted `Debug` for tool definition, call, result, outcome and turn spec; report labels are the host's name or `unknown` | domain `payload_types_never_render_their_text`; `tracer_accepts_a_reply_without_thinking_and_answers_an_unknown_tool_with_an_error` | `call-debug-derived`, `unknown-name-reported` |
| sec Medium x2: replay owner and retention | digest-bound owner, provider and pid; two-entry, byte-bounded recorder; `finish` hands over the record | `replay_releases_a_recording_only_to_the_owner_and_provider_it_belongs_to`, `replay_a_recorder_is_bounded_and_hands_its_record_over` | `replay-owner-unchecked`, `recorder-unbounded`, `recorder-quiet-short` |

Verification (observed, after the last edit; `cargo fmt --all` run): the entry-1 `verify` exits ran this many tests each: `tool_turn_round_trip` 12, `binding_mismatch_is_recorded` 9, `continuation_replay_s8` 10, `continuation_isolation_s8` 18, `anthropic_tool_turn` 5, `fixture_replay` 6, `continuation` (domain) 6, `request_plan_parity_31_4` 10, `a_continuation_the_driver_refuses` 1, `a_cassette_provider_refuses` 1, `composition_root_does_not_seed_manifest_scopes` 1; `check-kernel-baseline` PASSED (29349 lines, 89 files, pinned 29349). Whole suites (`--no-fail-fast`): maos-providers 258, maos-domain 426, maos-bench 161, maos-eval 131, maos-journey-test 151, xtask 1399, all passed; the listed maos-bin targets (`continuation_replay_s8`, `continuation_isolation_s8`, `request_plan_parity_31_4`, `operator_plane_24`, `cohort_daemon_smoke_13_5c`, `eval_distill_18_3`, `reasoning_intent_applied_32_1`) 217 passed; whole maos-bin 2051 passed and the same ten failed tests of the four known red binaries (`crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`). `maos-kernel-core` and its baseline, manifests, lockfile, WIT, CI, committed cassettes, Spirit archives and every committed golden are byte-identical to `0008d1c1`. The fixture-provider guard test (`a_fixture_replay_provider_refuses_a_continuation_before_a_reservation`, behind `--features fixture_replay`, not part of the default suites) ran 1 passed with the feature, and red with `fixture-preflight` planted at the guard (`check_intent` accepting).

## Operator exception (2026-12-18)

The operator (Myoungki Jung) explicitly excepts this ticket from a separate independent trace of its high-risk human acceptance checkpoint. The operator's acceptance of the ticket as done on 2026-12-18, given after the built and reviewed summary (two independent reviews, one fix round, the recorded limits), is the checkpoint decision. The synthetic-only fixtures, the audit limitation for the system prompt, tool definitions and tool results, and the baseline-red tests are accepted as recorded in this plan; no live vendor validation was performed.
