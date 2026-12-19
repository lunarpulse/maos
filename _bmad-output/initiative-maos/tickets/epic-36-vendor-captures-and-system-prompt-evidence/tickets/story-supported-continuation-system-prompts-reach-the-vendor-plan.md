---
title: 'Supported continuation system prompts reach the vendor'
type: feature
ticket: '3'
created: '2026-12-19'
status: built
baseline_revision: '52f0afc29a93adc70db383c24b58835e4117e22d'
route: full
route_source: auto
risk: high
review: deep
review_source: pinned
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context: []
warnings: []
deferred: []
---

<intent-contract>

## Intent

Preserve refusal of system-prompt tool turns for OpenAI Responses, Gemini signed turns and Kimi Chat Completions, while identifying the insufficient continuation evidence in a fixed secret-free diagnostic. Existing binding precedence, isolation, typed outcomes, transport behavior and Anthropic behavior remain unchanged.

## Boundaries & Constraints

**Always:** No transport or reservation on refusal; retain no-prompt behavior, byte goldens and artifact binding. Kernel stays at 29,349 lines. Verify all table transitions offline, including synthetic bound state for otherwise unreachable prompt-bound artifacts.

**Never:** Infer artifact validity from system-slot, cache or billing evidence; add vendor calls, dependencies, kernel, WIT, Cargo or CI changes.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected behavior |
|---|---|---|
| Initial | Prompt with supported vendor tool turn | Typed malformed refusal with vendor evidence diagnostic; no send or reservation |
| Unchanged | Prompt-bound held artifact, same prompt | Evidence-gate refusal; no send |
| Changed / removed | Prompt-bound artifact with different or absent prompt | Binding mismatch drop before evidence gate; no send |
| Control | No system prompt | Existing round trip and goldens unchanged |

</intent-contract>

## Code Map

- `crates/maos-providers/src/tool_turn.rs` — common vetting and typed refusal publication; preserve binding-before-gate ordering.
- `crates/maos-providers/src/{openai,gemini,kimi}_tool_turn.rs` — vendor surfaces and evidence descriptions.
- `crates/maos-providers/tests/continuation_s8/vendor_artifacts.rs` — fake transport and vendor turn controls.

## Tasks & Acceptance

- [x] Add fixed vendor evidence diagnostics without changing typed refusal or ordering.
- [x] Exercise initial vendor paths and resumed shared-vet transition matrix and secret sanitization; prove guard precedes reservation. AC4's resumed-provider transport limitation is recorded below.
- [x] Run scoped offline checks; record nonzero counts and planted reds with restored source comparison. Whole-bin comparison belongs to the orchestrator.
- [x] Perform rigorous self-review; independent review deferred to the orchestrator.

## Implementation Notes

Pre-build: tool_turn 1,224 lines, openai 1,560, gemini 450; kernel baseline gate passed at 29,349 lines / 89 files. Independent review deferred to the orchestrator; self-review performed before handoff.

The orchestrator authorized one test-only scope exception for the real guard witness: `crates/maos-bin/tests/operator_plane_24/system_prompt_budget_36_3.rs` and registration at `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs:2782-2783`; no maos-bin production change.

Planted reds, one per new test:
- Resumed gate diagnostic regression: replaced `refuse_system` with generic `malformed` at the resumed guard. `system_evidence_gate_preserves_binding_precedence` failed (0 passed, 1 failed) on missing evidence diagnostic; 1.17s. Restored with edit and `cmp /tmp/maos-363-tool-turn-original.rs crates/maos-providers/src/tool_turn.rs` identical; restored test 1 passed.
- Guarded initial gate regression: disabled the initial prompt guard. `system_prompt_evidence_refusal_precedes_reservation` failed (0 passed, 1 failed) after reaching the fake transport instead of the evidence refusal; 12.95s. Restored guard by edit, `cmp` identical; restored real-guard witness 1 passed (6.89s), zero sends and attempts.
- Existing modified test `vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire` passed (1 test) after restoration; it covers all six exact pins, vendor-specific initial diagnostic and no sends.

AC4 limitation: `system_evidence_gate_preserves_binding_precedence` exercises unchanged, changed and removed system prompts at the real shared vet entry, with prompt-bound synthetic artifacts minted by the production `hold` path. It is not a real-provider/fake-transport resumed witness: the production gate cannot mint prompt-bound artifacts through those providers. Initial requests use all three real providers and fake transport; the separate real GuardedProvider/ledger witness covers no sends and no reservation. The orchestrator directed this boundary be recorded rather than adding a production-visible test constructor.

Self-review: initial gate remains after owner, credential, tool and result checks; resumed binding mismatch and replay/completion precedence remain before the gate; diagnostic is selected solely by fixed provider identity and never formats request data. Anthropic still carries system prompts. Independent review deferred to the orchestrator; self-review performed.

## Plan Change Log

## Review Triage Log

Self-review: no additional findings. Independent review deferred to the orchestrator.

## Verification

- `cargo fmt --all --check`: passed final run (earlier failure came solely from concurrently edited xtask source).
- `cargo test --locked --offline -p maos-providers`: 326 passed, 3 ignored, 0 failed. Focused `system_evidence_gate_preserves_binding_precedence` and `vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire`: 1 passed each.
- `cargo test --locked --offline -p maos-domain`: 429 passed, 0 failed.
- `request_plan_parity_31_4`: 18 passed; `continuation_replay_s8`: 22 passed; `continuation_isolation_s8`: 35 passed; `known_models_parity_31_5`: 4 passed.
- `operator_plane_24`: 123 passed after workspace binary build; the first run had 20 failures from stale `maosctl`. Focused guard witness: 1 passed.
- `cargo build --workspace --bins --locked --offline` and `xtask build-test-fixtures`: passed, 18 fixtures.
- `xtask check-kernel-baseline`: passed before and after, 29,349 lines, 89 files, delta zero.
- Whole maos-bin comparison was interrupted after 588 passed, 11 failed, 8 ignored; six failures cited stale `maos-crypto-recording` after a source edit and five required `MAOS_T3_RUNTIME`. This is not a complete comparison against the eight-name baseline. Orchestrator will perform the whole-suite comparison at the join.

## Auto Run Result

Status: built

Fixed vendor-specific evidence diagnostics while retaining typed refusal and binding precedence. Files: `crates/maos-providers/src/tool_turn.rs`, `openai_tool_turn.rs`, `gemini_tool_turn.rs`, `kimi_tool_turn.rs`, `crates/maos-providers/tests/continuation_s8/vendor_artifacts.rs`; test-only exception `crates/maos-bin/tests/operator_plane_24/system_prompt_budget_36_3.rs` and registration in `budgets_24_6.rs:2782-2783`. No production changes outside providers.

Independent review and complete maos-bin comparison deferred to orchestrator; AC4 resumed fake-transport limitation is recorded above. No changes authorize system prompts or vendor calls.
