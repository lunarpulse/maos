---
title: 'The first tool turn keeps its continuation state'
type: feature
ticket: 1
created: '2026-12-18'
status: in-progress
baseline_revision: 'df1f652b0024985ba67d36120cdf7f59725c0298'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context:
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/anthropic-tool-turn-wire-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations.md
warnings: [oversized]
deferred: []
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
- [ ] Plan and evidence inventory committed before any fixture or production edit
- [ ] Before-goldens of every admitted Anthropic body captured on the unchanged tree, SHA-pinned, committed; synthetic fixtures and byte goldens committed before the cutover
- [ ] Domain continuation types; driver binding, projection and reply reading; per-driver refusals
- [ ] Tracer, registry authority, digest-only replay, budget liability, cassette providers
- [ ] Round-trip, binding, isolation, secrecy, replay and parity tests; verify registration in `tickets.toml`
- [ ] Planted reds, whole suites against the build-start baseline, kernel proof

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

## Plan Change Log

## Review Triage Log

## Design Notes

The continuation context rides beside the prompt, shared by clones, with a once-set outcome slot the driver answers in, like the model-observation slot. A refused call publishes `Dropped`/`Refused` there instead of fabricating a model observation; the error envelope carries one fixed sanitized message and no new kernel match arm is needed. One tool round only: a second request for tools is refused.

## Verification

**Commands:** see `tickets.toml` entry 1 `verify`; whole suites and kernel proof recorded in the run result.
