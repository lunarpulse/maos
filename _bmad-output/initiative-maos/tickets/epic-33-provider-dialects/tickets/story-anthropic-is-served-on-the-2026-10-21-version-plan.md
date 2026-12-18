---
title: 'Anthropic is served on the 2026-10-21 version'
type: feature
ticket: 3
created: '2026-12-18'
status: in-progress
baseline_revision: 'c545952bdec509356d72a5db036baa39839ee47f'
route: full
route_source: auto
risk: medium
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context:
  - _bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/anthropic-version-2026-10-21-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-33-provider-dialects/epic-33-provider-dialects.md
warnings: [oversized]
deferred: []
---

<intent-contract>

## Intent

**Problem:** The first-party Anthropic driver still sends `anthropic-version: 2023-06-01` and, on 4.x models, a caller temperature the new version rejects; judge provenance and evaluation comparability must stay truthful when it flips.

**Approach:** Flip the header to `2026-10-21` for exactly the tool-free single-turn shapes the reviewed note and rulings D1-D6 cover, drop all sampling parameters (recording `SamplingNotSent`), refuse everything else before transport and budget reservation, and prove the delta against committed before-goldens.

## Boundaries & Constraints

**Always:** Before-goldens committed first and pinned by SHA-256; after-goldens derived from them by the stated delta; one profile fact (`served`) carries the version-bounded coverage with the note's source URLs and `verified = "2026-12-18"`; refusals are sanitized and precede transport and budget reservation on every entry point; `Applied` reports what was sent.

**Never:** Kernel source or baseline edits, new dependency/feature/WIT/CI, live calls, other providers' bytes, pin policy, existing cassettes/archives, Bedrock/Vertex, manual `enabled`/`adaptive` thinking, dated snapshots, Fable 5.2, family-grammar extrapolation, a universal `top_p`/`top_k` default, new response parsing. Later tickets 33.1 and 34.1 own Responses and tool turns.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Covered 4.x with temperature | `claude-sonnet-4-6`, `Some(0.25)`, cap 32000 | header `2026-10-21`, body equals before-golden minus `temperature`; `Applied` has `SamplingNotSent`, `greedy_applied=false` | Degrade proceeds |
| Covered 5.x, no temperature | `claude-haiku-5-5`, `None` | header flipped, every other byte equal to before | none |
| Zero temperature, Refuse | covered id, `Some(0.0)`, `Refuse` | one sanitized refusal from all four entry points | zero POSTs, zero reservations |
| Uncovered id | dated snapshot, 5.2, future 5.6, undated 4.5 Opus | refused as model refusal | zero POSTs |
| Cap outside served range | cap `0` or above the model ceiling | fixed sanitized refusal | zero POSTs |
| Judge evaluation | covered judge, requested 0.0 | per-evaluation `judge_applied` greedy false and `sampling_not_sent` | old cassettes unchanged |

</intent-contract>

## Code Map

- `xtask/model-profiles.toml` -- `[providers.anthropic] api_version`; family layers gain `served`, docs, `verified`.
- `crates/maos-providers/src/model_profiles.rs`, `model_profiles/facts.rs` -- layer `served` field, load-time validation, `served_api_version` in resolved facts; `known_models.rs`/`admitted.rs` untouched (pin policy).
- `crates/maos-providers/src/request_plan.rs` -- `API_VERSION`, exact served table with output ceiling, `omit_temperature` retired; `PROFILE_VERIFIED`.
- `crates/maos-providers/src/anthropic.rs` -- header, `resolve` refusals (id, cap), sampling always omitted; `temperature_applied` retired.
- `crates/maos-bin/tests/request_plan_parity_31_4.rs`, `crates/maos-providers/tests/{model_resolver_s3b,anthropic_5_5_live_leg_correction,anthropic_2026_goldens}.rs`, `crates/maos-bin/tests/{reasoning_intent_applied_32_1,eval_distill_18_3}.rs` -- parity, goldens, refusal, provenance.
- Do not touch: `crates/maos-kernel-core`, `xtask/kernel-core-baseline.toml`, committed cassettes and Spirit archives, 31.4 and 33.2 before-goldens.

## Tasks & Acceptance

**Execution:**
- [ ] Evidence inventory and plan committed before any fixture, profile, header or production edit
- [ ] Before-goldens captured on the unchanged tree, SHA-pinned, committed; after-goldens derived and committed
- [ ] Profile fact, projection, driver cutover, parity test
- [ ] Goldens, delta, refusal, provenance and regression tests; migrate superseded tests
- [ ] User-facing evaluation note and steward runbook entry
- [ ] Planted reds, whole suites against baseline, kernel proof

**Acceptance Criteria:**
- Given the story's six criteria, when the verify commands and whole suites run, then every filter executes at least one test and no red is new against the build-start HEAD.

## Implementation Notes

No subagent tool exists in this run: the implementation and the review lenses are run sequentially by the builder.

Evidence inventory (before any fixture, profile, header or production edit). Note = `evidence/anthropic-version-2026-10-21-2026-12-18.md`.

| Note row | Reflected as |
|---|---|
| Version released; version history | `API_VERSION` in `request_plan`, profile `[providers.anthropic] api_version`, header; parity test pins both equal |
| Sampling removal, 400 even at defaults (versioning, migration guide) | Driver never sends `temperature`; `Applied` records `SamplingNotSent`, `greedy_applied=false`; `Refuse` intent refuses before transport |
| Thinking matrix, per model (thinking guide) | Existing `thinking.off` facts already equal the matrix; covered shapes O/D/B are those the driver can emit; the layer `served` fact lists the exact ids |
| Manual `enabled` + `budget_tokens` | Driver never emits it; not covered, not added |
| `max_tokens` strict ceiling per call; 128K / 64K (4.5) table | Served cap range `1..=max_output_tokens` per id (profile fact), refused outside; 300K batch ceiling and server-tool aggregates ignored; `max_tokens: 0` refused |
| Default sampling: temperature 1.0, `top_p` 0.99 for named models | User-facing comparability note; no numeric `top_p`/`top_k` assumed |
| `between_tools` only at `high` effort or below; `disabled` high-or-below on Opus 5 / Haiku 5.5 | Driver sends no effort field, so the switch rides the model default effort; parity test pins default effort at or below `high` for every served id that carries `max_effort` |
| Response blocks, stop reasons, usage | Parser unchanged (D5) |
| Not found: universal matrix / `top_p` `top_k` defaults / response delta | D1/D2 exact-id fail-closed; no universal default; no new parser |
| Platform scope (Bedrock restricts to 4.7+) | Excluded (D6); first-party `POST /v1/messages` only |

Rulings applied: Fable 5.2 and undated Opus 4.5 are named by the note but are not in the story's inventory table and the story says no new model is added, so they are refused; the two dated declared ids are refused (dated snapshot not established). Twelve ids are served.

## Plan Change Log

## Review Triage Log

## Design Notes

Coverage is the exact declared undated ids of the note's matrix (12 ids); everything else the profile resolves is refused. The driver sends no effort field, so a `disabled`/`between_tools` switch always goes out at the model's default effort (at or below `high` for those models); the parity test pins that. Sampling is omitted for every served id because the version removes it.

## Verification

**Commands:**
- the story's `verify` line -- expected: every filter runs at least one test, exit 0
