---
title: 'Malformed Anthropic tool replies retain usage'
type: bugfix
ticket: '6'
created: '2026-12-18'
status: built
baseline_revision: 'e64da496a96c6bac0985e26ac9c4795c4198f5bd'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context: []
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** An Anthropic tool-turn reply whose content or tool call cannot be kept whole is refused as a bare typed error before its usage is used, so a billed exchange leaves the host with no usage, while OpenAI, Gemini and Kimi tool turns already return such a reply as billable.

**Approach:** Read the usage and served model first. When the content, stop reason or a call is malformed and usage is valid, stage a refused reply (usage kept, no text, no calls, no handle, outcome `Refused(Malformed)`) through the shared staging, so the existing settlement publishes it only for the exact model. Without valid usage the refusal stays a typed error with nothing billed.

## Boundaries & Constraints

**Always:** Request bytes, valid tool turns, capped replies, second-round refusals, raw artifact bytes and binding are unchanged; a refused reply names no vendor text, calls or handle; guard order prepare -> check_intent -> reserve holds on every driver path.

**Never:** Bill or continue on missing/invalid usage, a mismatched or absent model (settlement withholds the model and publishes the fixed refusal), or an unreadable body or missing content array; add an outcome/error variant; touch kernel source, baseline, cassettes, archives, goldens, dependencies, `anthropic.rs`; echo ids, credentials, reply text or ticket chronology in diagnostics or comments.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Billed malformed | exact model, valid usage, bad block / bad call / bad stop / over limits | `Ok` response with usage, empty text, stop `continuation_refused`; observation published once; outcome `Refused(Malformed)` | none |
| No trustworthy usage | usage absent / partial / negative / above u32 | nothing billed, outcome `Refused(Malformed)` | typed `Serde` error |
| Other model | mismatch, absent, credential echo | usage kept, no model named, outcome `ReturnedModelMismatch`/`ReturnedModelMissing` | none |
| Unreadable | not JSON, no `content` array | no bill, no handle | typed `Serde` error |
| Valid / capped / final / second round | unchanged shapes | unchanged answers and outcomes | none |
| Intent refusal | sampling, cap out of range, credential pin, foreign origin, binding mismatch with a colliding credential fingerprint, recording, fixture replay | zero POSTs, zero reservations through a guard spy | typed refusal |

</intent-contract>

## Code Map

- `crates/maos-providers/src/anthropic_tool_turn.rs` -- `read_reply` now stages a refusal with usage through `Staged::refused`; `stage` reads the turn; the only production file changed.
- `crates/maos-providers/src/tool_turn.rs` -- `Staged::refused`, `settle`, `reject`; reused, unchanged. `anthropic.rs` calls `read_reply(...).settle(...)` unchanged.
- `crates/maos-providers/tests/continuation_s8.rs` -- two existing tests pinned the old bare error for billed malformed replies; they now assert the billed refusal.
- `crates/maos-bin/tests/operator_plane_24/anthropic_tool_budget_35_6.rs` -- real budget guard, router, adapter and ledger witnesses, mounted by one `mod` line in `budgets_24_6.rs`.

## Tasks & Acceptance

**Execution:**
- [x] `anthropic_tool_turn.rs` -- usage-first staging; nine `anthropic_malformed_usage_*` lib tests incl. counting host and guard-order spy
- [x] `continuation_s8.rs` -- billed-refusal assertions in the two malformed-reply tests
- [x] `anthropic_tool_budget_35_6.rs` -- host charge and failure outcome together; credential pin and recording refusals before a reservation
- [x] story Verification and entry `verify` -- added the maos-bin witness filter and the maos-bin suite

**Acceptance Criteria:**
- Given AC1-AC4 of the story, when the listed tests run, then each passes and each fails with its fix planted out.

## Implementation Notes

- Route full; the harness has no subagent tool, so the plan was implemented and reviewed in the main session.
- Ordering: content array presence (unchanged typed error), then usage and the exact-token served model, then the turn. `(malformed, valid usage)` -> `Staged::refused`; `(malformed, no usage)` -> `refuse` (published `Refused(Malformed)` and a typed error); `(well-formed, no usage)` -> `Staged::reject` (published `Refused(Malformed)` and the usage error); previously that last case published nothing.
- Settlement is the shared one: only the exact requested model publishes the staged outcome; any other model publishes the fixed returned-model refusal, keeps usage in the response, and names no model.
- Host accounting: a matched observation is settled by the budget guard at the validated usage (11 in / 30 out priced 10 100 against a 119 200 reservation); a reply without valid usage stays charged at its reservation. Observed in the maos-bin witness.
- No variant added; consumers of `ContinuationOutcome`/`ContinuationRefusal` outside providers (`continuation_tracer`, `continuation_replay`, `cassette_replay`, `model_attribution`) read the published outcome or the observation, not the response stop, and have no new arm. Kernel source untouched (`check-kernel-baseline` pass). Fixtures, cassettes, archives and goldens untouched; default request goldens pass unchanged.
- Guard order audited on `complete`, `check_intent`, `check_recording`, `complete_recorded` of the Anthropic driver, the fixture replay provider, and the recording wrapper behind the real guard; cassette replay's own refusals are covered by the existing `continuation_replay_s8` suite (green). The colliding-fingerprint control is a reloaded driver with the identical credential presented with another instance's artifact.
- Planted reds (restored with `cp` from a clean copy, `cmp` confirmed, each about 2-9 s incremental, 4 plants): P1 refuse instead of billing (`Err(refuse(..))`) -> 3 lib tests red; P2 `Staged::reject` -> bare error -> bills-nothing test red; P3 reserve before `check_intent` in the spy (superseded: the order is now proved through the real guard, see Review fix round 2); P4 as P1 against the real guard -> 2 maos-bin witnesses red.

## Plan Change Log

## Review Triage Log

### 2026-12-18 — Review pass
- verdicts: 3 findings — high 0, medium 0, low 3, false 0, maybe-false 0
- findings:
  - `[low]` `[reject]` A malformed reply on a resumed turn has no dedicated test — it takes the same `stage`/`Staged::refused` path as a first turn, and the resumed second-round refusal is pinned separately.
  - `[low]` `[reject]` A mismatched-model malformed reply returns usage to the host — that is the shared `settle` contract for every vendor and outcome; the budget guard prices only a matching observation.
  - `[low]` `[reject]` Cassette replay is not spied here — its refusal precedes any state and is pinned by `continuation_replay_s8`; the recording wrapper is spied through the real guard.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-providers --lib anthropic_malformed_usage` -- 9 passed
- `cargo test --locked --offline -p maos-providers --lib` -- 92 passed, 3 ignored; `-p maos-providers` all binaries green (continuation_s8 52 passed)
- `cargo test --locked --offline -p maos-bin --test operator_plane_24 anthropic_malformed_tool_reply` -- 4 passed (rebuild bins first)
- `cargo test --locked --offline -p maos-bin` -- whole-suite failing test names are compared with the baseline in the failing-test-name baseline comparison in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- exit 0, PASSED

## Auto Run Result

Status: built

- Summary: a malformed Anthropic tool reply with valid usage and the exact model is returned billable (usage once through the host's observation, empty text, no calls, no handle, `Refused(Malformed)`); without valid usage it stays a typed error and nothing is billed.
- Files: `crates/maos-providers/src/anthropic_tool_turn.rs`, `crates/maos-providers/tests/continuation_s8.rs`, `crates/maos-bin/tests/operator_plane_24/anthropic_tool_budget_35_6.rs`, the story's Verification, the entry's `verify`, this plan.
- Review: one quick lens run sequentially in the main session (no subagent tool); 3 low findings, all rejected with reasons above.
- Follow-up review recommended: false (nothing patched after review).
- Residual risks: a reply from another model still returns usage to the host with no model named (shared settlement); budget settlement keys on the observation match.

## Review fix round 2

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| High: error settlement read a slot shared with the caller, so a later attempt that published nothing was charged at an earlier reply's cost | `GuardedProvider` gives every metered dispatch whose request carries an observation slot a fresh private slot, settles a refused reply at its usage only when that observation's requested and returned model both equal the PRICED pin, otherwise keeps the reservation, and forwards the observation to the caller's slot after settling; a request without a slot is dispatched unchanged | `operator_plane_24 anthropic_malformed_tool_reply_each_dispatch_settles_on_its_own_observation`: billed first reply (10,100), then an unusable reply on the same slot stays at its 119,200 reservation; a reply from another model stays at 119,200; a request with no slot is dispatched unchanged and billed for its usage | settlement reads the shared request slot again -> that test red (and its Kimi twin) |
| Medium: the credential-pin witness never reached the driver (`budget_unpriced` first) | the synthetic credential is a served, explicitly priced model; a pin equal to it (tool turn) and a priced pin containing it (single turn) must both be `InferenceError::ModelPinRefused`, with zero POST, zero reservation and a sendable control; case labels only, no pin printed | `operator_plane_24 anthropic_malformed_tool_reply_credential_pins_are_refused_before_a_reservation` | credential check removed from `validate_request_model` -> red |
| Medium: the ordering proof lived in `GuardSpy` | `GuardSpy` and its reservation counter removed; provider tests keep only the driver's own refusals; the real `GuardedProvider` is exercised with priced, within-budget requests (fixed sampling, cap below range, foreign origin) and the recording wrapper (`RecordingUnsupported` named in the error and the published outcome) | `operator_plane_24 anthropic_malformed_tool_reply_intent_refusals_precede_the_real_guards_reservation`, `..._a_recording_refuses_the_turn_before_a_reservation`; lib `anthropic_malformed_usage_intent_refusals_are_the_drivers_own_and_never_reach_transport` | `check_intent` moved after `reserve` in `GuardedProvider` -> 4 witnesses red |
| Medium: baseline compared by target | whole-`maos-bin` failing test names are compared in the failing-test-name baseline comparison in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`; this plan no longer carries a by-target claim | n/a | n/a |

No new filter: the new tests are selected by the registered `anthropic_malformed_tool_reply` (6 tests) and `anthropic_malformed_usage` (9 tests) filters. Verification: `-p maos-bin --test operator_plane_24 anthropic_malformed_tool_reply kimi_refused_usage` 9 passed (6 + 3); `-p maos-providers` whole green (93 lib passed, 3 ignored).

## Review fix round 3

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| P1: with a reused, already-filled caller slot, a wrong-model reply returned `Ok` because the private slot hid the driver's refusal | the guard checks whether forwarding the private receipt to the caller's slot succeeded; when it did not and the reply names a model other than the one requested (or none), it returns the drivers' `Serde` refusal ("response model is missing or is not the requested model"); settlement is unchanged, the attempt stays at its reservation | `operator_plane_24 anthropic_malformed_tool_reply_a_reused_slot_still_refuses_a_wrong_model_reply` (second dispatch otherwise valid, names another model; earlier receipt kept; second row at its reservation, unsettled) | forwarding failure no longer refused -> red (1 failed) |

No new filter: selected by the registered `anthropic_malformed_tool_reply` filter (7 `operator_plane_24` tests). Verification: `operator_plane_24` whole 122 passed; `-p maos-providers` whole green; `check-kernel-baseline` PASSED (29349). Whole-binary baseline comparison: `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`.
