---
title: 'Reasoning intent and Applied reach every caller'
type: feature
ticket: '1'
created: '2026-12-17'
status: built
baseline_revision: 'efba64632510d03555fe743aa7f36e845ff59324'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context:
  - '{project-root}/_bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-reasoning-intent-and-applied-reach-every-caller.md'
  - '{project-root}/docs/testing/proof-contract.md'
warnings: []
deferred:
  - summary: >-
      Anthropic effort levels (low to max) are not sent; only thinking off or on is resolved, so a level is recorded as `effort_not_carried`.
    evidence: |-
      `RequestPlan` mirrors no effort-level wire facts and the story forbids changing the wire for a request without intent; with intent the field could be sent once the projection carries the reviewed levels and a parity check.
    location: >-
      crates/maos-providers/src/anthropic.rs (resolve_thinking)
    severity: low

---

<intent-contract>

## Intent

**Problem:** A caller cannot say how much thinking it wants, a provider cannot say what it applied, and a thinking-only answer cut off by `max_tokens` is thrown away as malformed (usage lost); four callers treat an empty answer as an answer or a parse failure.

**Approach:** Add the reasoning intent and `Applied` contract to `maos-domain` (request-side private field, `ModelObservation` fields, response methods), publish them from the provider drivers through the existing observation slot, journal them in the attribution frame, and make every caller refuse an empty cut-off answer after accounting, in that order, with zero kernel source change.

## Boundaries & Constraints

**Always:** Zero change under `crates/maos-kernel-core/src` and `xtask/kernel-core-baseline.toml`; no new field on `InferenceResponse`/`TokenUsage`/`ProviderAttribution`/`InferenceOptions`; no new variant of `ProviderError`/`InferenceError`/`StopReason`; request bodies without intent byte-identical; usage billed once; error text never carries provider text; account first, then judge the text; every acceptance criterion of the story holds.

**Never:** Edit kernel src or re-pin (take the blocked path with the exact line count instead); change any `Cargo.toml`, WIT, workflow, price, default model, pin policy or profile file; change a receipt, cassette, archive or sidecar schema; add a Responses or Kimi dialect; touch 32.2 (judge contract), 32.3 (cassette v2), 32.4 (archive) or 32.5 surfaces; give Mira or Nash a new typed diagnostic.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Empty cut-off answer at a caller | `stop_reason MaxTokens`, text blank, usage 5/8 | usage reported, then the caller's typed `IncompleteAnswer` | no provider text in the error |
| Cut-off answer with text | `MaxTokens`, text present | proceeds as today at every caller | callers' own parsers reject a truncated body |
| Empty complete answer | `StopSequence`, text empty | unchanged (out of scope) | none |
| Thinking-only cap exhaustion | Anthropic only `thinking` blocks, `max_tokens`, usage 5/8 | `Ok` response, text empty, `MaxTokens`, usage 5/8 | other text-less replies keep their `Serde` error |
| Greedy under unsatisfiable sampling | model rejects non-default temperature | temperature omitted, `SamplingNotSent` recorded | `Refuse`: `Serde` refusal before any transport call |
| Reasoning breakdown | Gemini `thoughtsTokenCount` / OpenAI `reasoning_tokens` | published `reasoning_tokens`; billed total unchanged | over `u32`, non-integer or greater than `output_tokens`: `Serde` |
| Request with no slot | replay or `capture = false` | nothing journaled | none |

</intent-contract>

## Code Map

- `crates/maos-domain/src/ports/inference.rs` -- the contract: `ReasoningIntent`, `Effort`, `Unsatisfiable`, `Determinism`, `Applied`, `AppliedParams`, `Degradation`, `IncompleteAnswer`, private `reasoning` field, `ModelObservation` fields, `incomplete()`/`text_or_incomplete()`.
- `crates/maos-providers/src/{provider,anthropic,openai,gemini,ollama,request_plan}.rs` -- `finish_live` gains `Applied` and the breakdown; per-driver resolution; Anthropic thinking-only reply.
- `crates/maos-bin/src/model_attribution.rs` -- the attribution frame gains `intent`, `applied`, `reasoning_tokens`.
- `spirits/{researcher,butler,orchestrator}/src/lib.rs`, `crates/maos-spirit-hello/src/lib.rs` -- new `IncompleteAnswer` variants after accounting; `crates/maos-bench/src/halt_eval.rs` -- the two harness matches keep classifying an empty answer as "not a judgement".
- Frozen, not edited: `spirits/mira/src/task.rs`, `spirits/nash/src/lib.rs`, `crates/maos-eval/src/distill_replay.rs` (witness tests only), `crates/maos-bench/src/spirit_replay/*`, all of `crates/maos-kernel-core/src`.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-domain/src/ports/inference.rs` -- contract types, request field, response methods, unit tests -- boundary A
- [x] `crates/maos-providers/src/provider.rs`, `tests/model_attribution_f1.rs`, `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs` -- migrate the three `ModelObservation` literals -- boundary A
- [x] Researcher, Butler, Orchestrator, Hello, `halt_eval.rs` -- `IncompleteAnswer` after accounting, plus witnesses for Mira, Nash and the judge -- boundary A
- [x] `anthropic.rs`, `request_plan.rs`, `openai.rs`, `gemini.rs`, `ollama.rs`, `provider.rs`, `model_attribution.rs` -- resolution, `Applied`, breakdown, frame keys, tests -- boundary B
- [x] `anthropic.rs` and `anthropic_5_5_live_leg_correction.rs` -- thinking-only incomplete `Ok` -- boundary C
- [x] `tickets.toml` entry `verify` -- already identical to the story's list (compared byte for byte); not edited

**Acceptance Criteria:**
- Given the story's ten criteria, when the verify list and the whole touched-crate suites run, then every named filter runs a nonzero number of tests and the kernel delta is empty.

## Implementation Notes

- Plan checkpoint: the operator approved this story's plan on 2026-12-17, as written, with boundaries A, B and C. No harness subagent tool exists in this run, so the implementation and the review lens are run sequentially in the main session.
- `IncompleteAnswer` is both the return of `InferenceResponse::incomplete()` and the typed error (the story's `Incomplete { stop, has_text }` carries a `stop` that is always `MaxTokens`, so the one type serves).
- Researcher's lifecycle `refusal_code` gets `incomplete-answer` (an exhaustive match, not in the story's list).
- `maos-bench` `halt_eval.rs` classified an empty reply (`Proposal` / `Completion`) as "no verdict"; the two matches keep that for the new variants so replay outcomes do not change.
- Boundary A commit leaves the providers publishing `Applied::NOT_CAPTURED` and `reasoning_tokens: None`; boundary B replaces them. Commits: A `a9050e68`, B `aefe7e0d`, C `8330a3dd`, then the review fixes and this plan.
- Thinking resolution (Anthropic): effort `None` keeps today's wire (the off switch a model carries, else the model default); `Off` uses the switch, else is `thinking_off_unavailable` on a model that thinks by default; a level leaves the switch off the wire on a model that thinks by default (level recorded `effort_not_carried`) and is `thinking_on_unavailable` where the driver cannot enable thinking. Sampling is then omitted when the model rejects a non-default temperature or thinking resolved to on. `request_plan::thinking_default_on` is a new projection fact, pinned by the parity test against `thinking.default_on` for every id; `PROFILE_VERIFIED` is pinned to the newest Anthropic `verified` date.
- Per-caller outcome for a cut-off answer that has text (proceeds as today): Researcher returns the text to its JSON finding parser (a truncated body falls back to the deterministic summary); Butler and Orchestrator hand it to `parse_proposal` / `parse_ambiguity`, which refuse a truncated body; Hello returns it as the introduction; Mira and Nash parse or phrase-check it as before; the judge reads it through `judge_verdict`.
- Readers of `inference:model-attribution:v1` (`inference_mode_15_6`, `model_attribution_cost_f1`, `workflow_live_cli`) read named keys; none rejects unknown keys (they passed on the final tree).
- `xtask abi-diff` covers only `crates/maos-spirit-abi` (`xtask/src/abi_diff.rs` `MANIFEST`), which has no `maos-domain` dependency, so it does not cover this contract change. It was run anyway (toolchain present): `{"passed":true,...}`.
- Migrated or extended existing files and why: `crates/maos-providers/tests/model_attribution_f1.rs` and `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs` (the `ModelObservation` literals gain `applied` and `reasoning_tokens`); `crates/maos-providers/tests/anthropic_5_5_live_leg_correction.rs` (the `max_tokens` text-less case is now the `Ok` incomplete answer, the typed-error case uses `end_turn`, empty and missing `content` unchanged); `crates/maos-bin/tests/request_plan_parity_31_4.rs` (also pins `thinking_default_on` and the review date); `crates/maos-bench/src/halt_eval.rs` (two matches keep an empty reply as "no verdict"). No existing test asserted an empty completion accepted by Researcher or Hello, or `Proposal`/`Completion` for an empty one, so none needed rewriting; the whole suites stayed green.
- Kernel delta: `git diff efba64632510d03555fe743aa7f36e845ff59324..HEAD -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` is empty; `xtask check-kernel-baseline`: `PASSED (maos-kernel-core/src = 29349 lines, 89 files, pinned 29349)`; `-p xtask --test kernel_pin_content_hash_16_0`: 25 passed. No `Cargo.toml`, `Cargo.lock`, WIT, workflow, price or profile file changed.
- Baseline-equal red: `maos-bin --test directed_task_22_4` fails `a2a_peer_task_round_trips_through_the_real_installed_spirit` (10 passed, 1 failed) both at `efba6463` and at HEAD (stale fixture binaries from Dec 10). A first run at HEAD under load showed 6 failures that did not reproduce. `operator_plane_24` reports `maosctl_stale` until `cargo build -p maos-cli --bin maosctl` is rerun after any `maos-domain` edit; it is 97 passed after that.

## Plan Change Log

## Review Triage Log

### 2026-12-17 — Review pass
- verdicts: 5 findings — high 0, medium 0, low 4, false 0, maybe-false 1
- lens: the quick lens was run sequentially in the main session over the full diff (no subagent tool in this harness).
- findings:
  - `[low]` `[patch]` `clippy::redundant_guard` on `Some(t) if t == 0.0` in `InferenceRequest::determinism` and an unused `InferenceOptions` import on a line this change edited in `anthropic.rs` — rewritten with an `if` (a literal pattern would not match `-0.0`) and the import moved into the test module; clippy then shows 0 diagnostics on added lines.
  - `[low]` `[reject]` `plain_applied` builds an `AppliedParams` in `check_recording` and drops it — one small allocation on a pre-call check that never runs on the hot path of a completion; the fix would split the function for no consumer benefit.
  - `[low]` `[reject]` `halt_eval` now maps `IncompleteAnswer` to "no verdict" like `Proposal` and `Completion` — intended: replay outcomes for an empty reply must not change; evidence is the unchanged `eval_halt_18_2` and `eval_halt_orchestrator` targets.
  - `[low]` `[defer]` Anthropic effort levels are not sent (recorded as `effort_not_carried`) — needs reviewed level facts in the projection; recorded under `deferred`.
  - `[maybe-false]` `[reject]` `reasoning_breakdown` refuses a `null` leaf as strictly as any non-integer, which an OpenAI-compatible server might send — the story asks for the same typed refusal when present and non-integer; no such server is in the admitted set and a lenient read would silently drop billing evidence; a `null` container (`completion_tokens_details: null`) is accepted as absent.

## Auto Run Result

Status: built

- Summary: the domain carries `ReasoningIntent`, `Determinism`, `Applied` and `IncompleteAnswer`; the Anthropic driver resolves thinking before sampling and records what it applied; every driver publishes `Applied` and the reasoning breakdown through the observation slot, which the attribution frame journals; a thinking-only reply cut off at the cap is an `Ok` incomplete answer that keeps its usage; Researcher, Butler, Orchestrator and Hello refuse an empty cut-off answer after accounting. Zero kernel source.
- Files changed: `crates/maos-domain/src/ports/inference.rs`; `crates/maos-providers/src/{provider,anthropic,openai,gemini,ollama,request_plan}.rs`; `crates/maos-bin/src/model_attribution.rs`; `spirits/{researcher,butler,orchestrator,nash}/src/lib.rs`; `crates/maos-spirit-hello/src/lib.rs`; `crates/maos-bench/src/halt_eval.rs`; `crates/maos-eval/src/distill_replay.rs` (witness test); tests: `crates/maos-bin/tests/reasoning_intent_applied_32_1.rs` (new), `request_plan_parity_31_4.rs`, `operator_plane_24/budgets_24_6.rs`, `crates/maos-providers/tests/{model_attribution_f1,anthropic_5_5_live_leg_correction}.rs`, `spirits/mira/tests/signal_baseline_28_4.rs`.
- Review: patches 1 (low), deferred 1 (low, Anthropic effort levels), rejected 3 (plain_applied allocation, halt_eval mapping, null-leaf strictness) with the reasons above.
- Follow-up review recommended: false (no high or medium entry was patched).
- Planted reds (proof contract: one per criterion, each in place in the real tree, restored with `cp` from a backup taken first, restore proven by an empty `diff`):
  - criterion 4: `anthropic.rs` `resolve_with` decides sampling (with thinking assumed off) before thinking. Red: `thinking_aware_sampling_resolves_thinking_before_sampling` FAILED `synthetic-model: sampling must be decided from the resolved thinking state` (7 passed, 1 failed). Touch 0 s, red 1 s, restore and green 1 s.
  - criterion 5: `openai.rs` `parse_openai_response` adds `reasoning_tokens` to `output_tokens`. Red: `openai_reasoning_tokens_are_observed_inside_the_billed_output_once` FAILED `left: [130] right: [80]`, and `a_breakdown_larger_than_the_billed_output_is_a_malformed_reply` FAILED (7 passed, 2 failed). Touch 0 s, red 6 s, restore and green 7 s.
  - criterion 7: `anthropic.rs` `parse_response` takes the early `Serde` return for every text-less reply. Red: `thinking_only_incomplete_preserves_usage` and `thinking_only_incomplete_preserves_usage_in_the_host_slot` FAILED with `Serde("no text content block (block types: [\"thinking\", \"redacted_thinking\"], stop_reason: \"max_tokens\")")`, and the `anthropic_5_5_live_leg_correction` test `a_thinking_only_reply_cut_off_at_the_cap_is_an_incomplete_answer_with_its_usage` FAILED. Touch 0 s, red 1 s, restore and green 1 s.
  - criterion 6: `spirits/researcher/src/lib.rs` `complete_bound` without the `text_or_incomplete` check. Red: `researcher_survey_rejects_empty_incomplete_after_usage` FAILED at the `IncompleteAnswer` assertion (`lib.rs:1992`). Red 0.5 s, restore and green 1 s.
  Wall-clock figures are the shell's incremental-build timings; no cold build is included.
- Verification (all `env -u CI -u GITHUB_ACTIONS ... --locked --offline`, exit 0, passed counts): `xtask check-kernel-baseline` PASSED; `-p maos-domain` 419; `-p maos-providers --lib thinking_aware_sampling` 8; `-p maos-providers --lib thinking_only_incomplete_preserves_usage` 4; `-p maos-providers --test anthropic_5_5_live_leg_correction` 25; `-p researcher --lib researcher_survey_rejects_empty_incomplete_after_usage` 1; `-p butler --lib butler_empty_incomplete_is_typed_not_a_parse_error` 1; `-p orchestrator --lib orchestrator_empty_incomplete_is_typed_not_a_parse_error` 1; `-p maos-spirit-hello --lib hello_empty_incomplete_is_an_error_not_an_empty_introduction` 1; `-p mira mira_empty_incomplete_keeps_signal_format_error` 1; `-p nash --lib nash_empty_incomplete_keeps_the_empty_refusal` 1; `-p maos-eval --lib judge_incomplete_empty_keeps_the_invalid_verdict_refusal` 1; `-p maos-bin --test reasoning_intent_applied_32_1` 10. Whole suites: `maos-providers` 187, `researcher` 93, `butler` 121, `orchestrator` 81, `maos-spirit-hello` 24, `mira` 50, `nash` 35, `maos-eval` 126, `maos-bench` 145, `maos-shell` 26. `maos-bin`: 49 inference-touching targets plus `operator_plane_24`, `workflow_live_cli`, `researcher_inference_18_3`, `recall_mediation_17_3d` and `request_plan_parity_31_4` (610 passed; the only red is the baseline-equal `directed_task_22_4` failure above, and `operator_plane_24` is 97 passed after the `maosctl` rebuild). `cargo fmt --all --check` clean. `cargo clippy` over the touched crates with lints capped: 848 diagnostics, 0 on added lines (two deny-level lints in untouched files `collector.rs` and `purge.rs` pre-exist). `cargo check --workspace --tests` compiled after boundary A.
- Residual risks: the hosted CI matrix and `cargo run -p xtask -- prepush` were not run; `directed_task_22_4` stays red at baseline for stale fixtures; the container image size was not measured.

## Verification

**Commands:**
- the story's `verify` list, each with `env -u CI -u GITHUB_ACTIONS ... --locked --offline`, plus the whole suites of the touched crates and `cargo fmt --all --check`.

## Review fix round

1. **Refused intent charged as spend (HIGH).** `Provider::check_intent` (default accepts) is implemented by the four drivers with the same resolution their request builder uses and forwarded by `AdmittedModels`. `GuardedProvider` checks the pinned request right after admission and, on refusal, releases the attempt through the new `BudgetControl::release` (ledger `not_dispatched`, zero spend) without calling the driver. Malformed replies still settle as unknown spend. Test: `a_locally_refused_reasoning_intent_is_not_spend_but_a_malformed_reply_is` (`operator_plane_24/budgets_24_6.rs`, real Anthropic driver behind the guard: zero POSTs and zero spend for a refused `Off`+`Refuse` on `claude-fable-5`; control malformed reply charges 103000). Planted red: guard's `check_intent` call replaced by `Ok(())` -> spend 103000 vs 0; restored by cp.
2. **Scorer dropped the report on `IncompleteAnswer` (HIGH).** `hello_score.rs::score_cell` now reports `IncompleteAnswer` as a failed pin (`incomplete_answer`, zero envelope credit). Test: `an_empty_capped_completion_fails_its_pin_and_the_others_are_still_scored`. Planted red: arm disabled -> `strict run refused: ... cut off before any text`; restored by cp. Other scorers: `halt_eval.rs` already matches butler/orchestrator `IncompleteAnswer`; researcher, mira and nash have no bench score match on these errors, so none to fix.
3. **Explicit `Off` refused on models with a guaranteed switch (MEDIUM).** `RequestPlan::thinking_off_accepted` (reviewed `guaranteed` off value, filled for opus/sonnet/haiku/fable steps) is read only for explicit `Off` on a default-on model without a default switch; default bytes unchanged. Parity test compares the field with the full resolver for every id. Tests: `an_explicit_off_uses_the_switch_a_model_is_guaranteed_to_accept` (sonnet-5, opus-5 send `disabled`; fable-5 refused, zero transport calls). Planted reds: resolver ignoring the field -> provider test red; one table step's field set to `None` -> parity red (`claude-opus-4-7`); both restored by cp.
4. **Marker test (LOW).** The refusal test now sends `PROMPT-TEXT-MARKER` as the prompt; historical wording reworded in `anthropic.rs` and `model_resolver_s3b.rs`. Planted red: appending the prompt to the refusal text -> red; restored.
