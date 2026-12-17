---
title: 'Reasoning intent and Applied reach every caller'
type: feature
ticket: '1'
created: '2026-12-17'
status: in-progress
baseline_revision: 'efba64632510d03555fe743aa7f36e845ff59324'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context:
  - '{project-root}/_bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-reasoning-intent-and-applied-reach-every-caller.md'
  - '{project-root}/docs/testing/proof-contract.md'
warnings: []
deferred: []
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
- [ ] `anthropic.rs`, `request_plan.rs`, `openai.rs`, `gemini.rs`, `ollama.rs`, `provider.rs`, `model_attribution.rs` -- resolution, `Applied`, breakdown, frame keys, tests -- boundary B
- [ ] `anthropic.rs` and `anthropic_5_5_live_leg_correction.rs` -- thinking-only incomplete `Ok` -- boundary C
- [ ] `tickets.toml` entry `verify` -- make it the story's list

**Acceptance Criteria:**
- Given the story's ten criteria, when the verify list and the whole touched-crate suites run, then every named filter runs a nonzero number of tests and the kernel delta is empty.

## Implementation Notes

- Plan checkpoint: the operator approved this story's plan on 2026-12-17, as written, with boundaries A, B and C. No harness subagent tool exists in this run, so the implementation and the review lens are run sequentially in the main session.
- `IncompleteAnswer` is both the return of `InferenceResponse::incomplete()` and the typed error (the story's `Incomplete { stop, has_text }` carries a `stop` that is always `MaxTokens`, so the one type serves).
- Researcher's lifecycle `refusal_code` gets `incomplete-answer` (an exhaustive match, not in the story's list).
- `maos-bench` `halt_eval.rs` classified an empty reply (`Proposal` / `Completion`) as "no verdict"; the two matches keep that for the new variants so replay outcomes do not change.
- Boundary A commit leaves the providers publishing `Applied::NOT_CAPTURED` and `reasoning_tokens: None`; boundary B replaces them.

## Plan Change Log

## Review Triage Log

## Verification

**Commands:**
- the story's `verify` list, each with `env -u CI -u GITHUB_ACTIONS ... --locked --offline`, plus the whole suites of the touched crates and `cargo fmt --all --check`.
