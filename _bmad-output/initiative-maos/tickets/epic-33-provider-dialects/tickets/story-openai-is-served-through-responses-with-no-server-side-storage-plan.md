---
title: 'OpenAI is served through Responses with no server-side storage'
type: feature
ticket: 1
created: '2026-12-18'
status: in-progress
baseline_revision: '405d5384ea15294321e3332b16567d4654b03d62'
route: full
route_source: auto
risk: medium
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context:
  - '_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/openai-responses-wire-2026-12-18.md'
  - 'docs/runbooks/model-profile-steward.md'
warnings: [oversized]
deferred: []
---

<intent-contract>

## Intent

**Problem:** OpenAI reasoning models (`gpt-sol`) are still sent through Chat Completions: no `store:false`, no reviewed effort field, sampling the vendor does not document for them, no cap-exhaustion outcome that keeps usage.

**Approach:** Select Responses only for the three reviewed `gpt-sol` ids (5.6, 6, 6.1) through a profile-declared, non-inherited layer fact and a compact driver projection checked against the full resolver. Send one stateless `POST /v1/responses` with the reviewed fields, map completed and cap-exhausted replies with their usage, keep the recorded receipt and exact-model checks, answer HTTP 400 with a fixed generic body. Mini pins, Kimi and every other provider keep their exact Chat bytes.

## Boundaries & Constraints

**Always:** guard order prepare, `check_intent`, reserve, in every entry point; every refusal is fixed text with no model id, credential, prompt or vendor string; before-goldens committed first and pinned by SHA-256, after-goldens derived from them by the stated delta; vendor facts enter the profile only with the note's URL and `2026-12-18`; the five `Not found` items and D5-D12 are policies, never vendor guarantees; `store:false` is not zero retention.

**Never:** kernel source or baseline, WIT, dependency, feature, CI, live call, new error/outcome variant, any pin/default/price change, streaming, continuation, tools, runtime discovery or fallback, committed cassette/archive byte, 34.1 work.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected | Error handling |
|---|---|---|---|
| Selected request | `gpt-5.6-sol`, `gpt-6-sol`, `gpt-6.1-sol`, cap >= 16 | one POST `/v1/responses`, body `{input, max_output_tokens, model, [reasoning.effort], store:false}`, no sampling | none |
| Cap 15 / unreviewed Sol version / effort neighbor under Refuse | otherwise valid | refused by `check_intent` before reserve and transport | fixed generic text, zero calls |
| Sampling asked | temperature 0, 0.25 | omitted, `SamplingNotSent` recorded | `Refuse` refuses pre-transport |
| Completed / incomplete(max_output_tokens) | usage present | Ok, usage inclusive, `MaxTokens` on cut-off, partial or empty text | other status or reason, null or absent usage: malformed refusal |
| Recorded | any non-fixture `id`, `model` equal to pin | receipt returned | missing, duplicate, malformed id or substituted model refused |
| HTTP 400 | any body | `ProviderRejected{400}` with fixed body | other statuses unchanged |
| Mini, Kimi, others | unchanged | byte-identical Chat body and path | none |

</intent-contract>

## Code Map

- `crates/maos-providers/src/openai.rs` -- driver: `Dialect`, `resolve`, body, parse, four entry points
- `crates/maos-providers/src/request_plan.rs` -- compact projection; `serviceable`
- `crates/maos-providers/src/model_profiles.rs`, `model_profiles/facts.rs` -- loader and facts (new layer field `dialect`, sampling `omitted`)
- `xtask/model-profiles.toml`, `xtask/model-profile-*` -- reviewed facts, resolved golden, steward baseline and decisions, evidence file
- `crates/maos-providers/tests/openai_round_trip_test.rs`, `error_body_rejection_live_leg.rs`, `recorded_completion_28_4.rs`, `fixtures/` -- goldens and driver legs
- `crates/maos-bin/tests/request_plan_parity_31_4.rs`, `operator_plane_24/budgets_24_6.rs` -- parity, shipped pins, budget order
- `crates/maos-bench/src/distill_eval.rs` -- live judge preflight reads `serviceable`
- Read-only: `crates/maos-bin/src/egress_usage.rs` (already routes `/v1/responses`), `crates/maos-kernel-core`

## Tasks & Acceptance

**Execution:**
- [ ] `docs` -- plan and evidence inventory committed before any fixture or production edit
- [ ] `crates/maos-providers/tests/fixtures/openai_wire_before_33_1.txt` -- before goldens captured on the unchanged tree and pinned by digest
- [ ] `xtask/model-profiles.toml` + loader -- `dialect` layer, `omitted` sampling, Sol facts with note URLs; steward files regenerated with delegated decision rows
- [ ] `crates/maos-providers/src/request_plan.rs`, `openai.rs` -- projection, Responses driver, generic 400
- [ ] `crates/maos-providers/tests`, `crates/maos-bin/tests` -- after goldens, store_false, incomplete, error, recorded, parity, shipped pins, budget order
- [ ] runbook and story -- retention qualification, verify exits registered

**Acceptance Criteria:**
- Given the story's eight criteria, when the verify exits and whole suites run, then every exit runs at least one test, reds equal baseline, kernel delta is 0 and each planted red fails its test.

## Implementation Notes

No subagent tool exists in this run: implementation and the review lens run sequentially in one session.

## Evidence Inventory

Note: `evidence/openai-responses-wire-2026-12-18.md` (vendor sources retrieved 2026-12-18). Checked against the story: no row contradicts it, so the gate clears; its historical disposition predates D5-D12. Documented rows are reflected as shown; the Not found items are fail-closed application policies, not vendor guarantees.

| Fact | Note row | Documented | Reflected in |
|---|---|---|---|
| Responses and Chat both supported for 5.6, 6, 6.1 Sol | 5.6 / 6 / 6.1 dialect | yes | profile `dialect` layers; Chat remains for mini and other ids (D5, policy) |
| `POST /v1/responses` | Endpoint and method | yes | driver path |
| Single user prompt as string `input` | Single user prompt | yes | body `input` string (D8) |
| `max_output_tokens`, minimum 16 | Output cap | yes (generic reference) | preflight refusal below 16 |
| `reasoning.effort` shape and per-version values | Effort rows for 5.6, 6, 6.1 | yes | projection levels equal profile `effort.levels`; 6.1 has no `none` (D7) |
| `store:false` | `store:false` | yes, API storage only | body; retention qualification recorded in the runbook and profile comment (D12) |
| Sampling names | Sampling names and acceptance | partial | never sent for Sol (D6; Not found 4) |
| Output item structure, any order | Success output structure | yes | text from message items, reasoning never returned |
| Status values | Response status | yes, optional | only `completed` or `incomplete` accepted |
| Usage shape and reasoning breakdown | Usage and reasoning breakdown | yes, optional | usage required, breakdown carried once; family `usage_reasoning_key` |
| Cap exhaustion reason | Incomplete cap hit | yes except usage guarantee | `incomplete` with `max_output_tokens` only; absent usage malformed (D10; Not found 3) |
| Response id | Response ID and receipt | partial | bounded printable non-fixture receipt, no `resp_` rule (D9; Not found 2) |
| Returned model | Returned model | partial | exact echo of the pin, conservative policy (D9; Not found 1) |
| HTTP 400 | HTTP 400 body and statuses | partial | fixed generic body (D11; Not found 5) |
| Retention | Retention qualification | yes | runbook and profile comment (D12) |

## Plan Change Log

## Review Triage Log

## Design Notes

- Selection is a per-layer, non-inherited `dialect = { name = "responses", ids = [...] }` like `served`; an exact `[[models]]` entry for such an id is refused at load. The driver table mirrors it and is compared with the flattened declaration.
- Sampling for the Sol family is the reviewed request policy `omitted` (the vendor statement stays in comments); `usage_reasoning_key` for the family is the Responses path.

## Verification

**Commands:** the story's `verify` line plus the whole `-p xtask`, `maos-providers`, `maos-bin`, `maos-bench`, `maos-eval`, `maos-journey-test` suites and `check-kernel-baseline`.
