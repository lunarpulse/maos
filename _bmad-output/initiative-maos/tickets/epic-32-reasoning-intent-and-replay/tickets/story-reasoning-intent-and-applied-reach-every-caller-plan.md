---
title: 'Reasoning intent and Applied reach every caller'
type: feature
ticket: 1
created: '2026-12-16'
status: built
baseline_revision: 'aeab73c9a641a305a583da2b98c28a1547eca9d4'
route: full
route_source: auto
risk: high
review: thorough
review_source: auto
lenses_ran: [accounting, caller-semantics, domain-and-kernel-boundary]
review_loop_iteration: 1
followup_review_recommended: false
context: ['{project-root}/docs/testing/proof-contract.md']
warnings: ['oversized']
deferred: []
---

<intent-contract>

## Intent

**Problem:** Callers cannot say how much thinking or determinism they want, drivers cannot record what they applied, the vendor reasoning-token count is dropped, and a reply spent entirely on thinking is either an unaccounted error (Anthropic) or an unnoticed empty string, so callers treat it as a parse failure or an empty result.

**Approach:** Add intent, an `Applied` record, an optional reasoning-token count and a derived `ReplyOutcome` to the domain contract. Drivers return a thinking-only token-cap stop as an `Ok` response with its usage, so the kernel accounts for it, and Spirits refuse empty or incomplete text after accounting with a typed reason.

## Boundaries & Constraints

**Always:** `output_tokens` stays the billed total; `reasoning_tokens` is informational and never added or billed twice. Unrecorded history and drivers that do not observe their wire are `Applied::Unrecorded`; nothing is inferred from a model list. Intent is honored where the model allows it and any degradation is recorded, never silent. The request, response and error wire bytes of existing admitted requests do not change. Usage is reported to the context port before any refusal.

**Never:** Kernel behavior change. The only kernel edit is two test-only struct-literal initializers in `crates/maos-kernel-core/src` (`inference/mod.rs`, `inference/router.rs`) plus the exact baseline re-pin under the 23,000 alarm. No new `ProviderError`, `InferenceError` or `StopReason` variant. No cassette, archive, packet or judge-contract change (32.2-32.4). No new dependencies, features, env vars, gates or WIT. No live call or spend.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Thinking-only cap stop | Anthropic reply with only thinking blocks, `max_tokens`, usage | `Ok` with empty text, `MaxTokens`, exact usage and optional breakdown | Malformed content array still errors |
| Breakdown | Vendor reports reasoning subset | `reasoning_tokens = Some(n)`, `output_tokens` unchanged | Absent means `None`; invalid present value errors as today |
| Greedy on a thinking model | `PreferGreedy`, resolved thinking on | No temperature sent, `Applied::Recorded` with `Omitted` | Never silent |
| Empty text, any stop | Caller gets blank text | Typed refusal after usage is reported | No fallback to a fake result |
| Partial text | `MaxTokens` with text | Unchanged caller behavior (existing parser decides) | Parser error as today |
| Legacy fixtures and replay | No applied data | `Applied::Unrecorded`, `reasoning_tokens: None` | Never invented |

</intent-contract>

## Code Map

- `crates/maos-domain/src/ports/inference.rs` -- DONE by orchestrator: `ReasoningIntent`, `Determinism`, `Applied`, `AppliedSettings`, `ReplyOutcome` + `InferenceResponse::outcome`, `TokenUsage.reasoning_tokens`, new `InferenceOptions` fields.
- `crates/maos-providers/src/{anthropic,openai,gemini,ollama,provider,model_wire,fixture_replay}.rs` and tests -- usage breakdown, thinking-only `Ok`, thinking-aware sampling, `Applied`.
- `spirits/{researcher,butler,orchestrator,mira,nash}` and `crates/maos-spirit-hello` -- refuse empty or incomplete text after accounting.
- Every other struct literal of `InferenceOptions`, `InferenceResponse`, `TokenUsage` (workspace tests, benches, replay readers) -- mechanical initializers.
- Kernel: only the two test literals already edited.

## Tasks & Acceptance

**Execution:**
- [x] Providers: breakdown, thinking-only `Ok`, thinking-aware sampling, `Applied`.
- [x] Callers: Researcher, Butler, Orchestrator, Hello, Mira, Nash typed refusal after accounting.
- [x] Workspace migration of literals; kernel re-pin (29,353 lines; 22,952 Tokei, under the 23,000 alarm).
- [x] Library tests with the exact verify filter names.

**Acceptance Criteria:**
- Given a thinking-only reply at the cap, when a driver parses it, then the response is `Ok` with empty text, `MaxTokens` and exact usage, and the kernel accounts for it.
- Given a vendor breakdown, when parsed, then it is kept and totals do not change.
- Given greedy intent on a model that refuses sampling while thinking, then no sampling is sent and `Applied` says so.
- Given empty or incomplete text, when each Spirit receives it, then usage is reported first and the failure is typed, not a parse error and not an empty result.

## Implementation Notes

- Decision (2026-12-16, operator): authorize only the two test-literal initializers in kernel `src` and the exact baseline re-pin under the existing 23,000 alarm.
- Decision (2026-12-16, operator): Mira and Nash also refuse an empty or incomplete reply with a distinct typed reason after accounting.
- Decision (2026-12-16, delegated): incomplete is derived, not stored: `ReplyOutcome` from stop reason and text. Only Anthropic records `Applied` now; other drivers stay `Unrecorded` until their dialect story. The judge contract is 32.2.

## Plan Change Log

## Review Triage Log

### 2026-12-16 - Independent review, round 1

- Accounting lens: `High` intent must not send the off switch; thinking-only exception must validate block payloads; reasoning above billed output and a null breakdown leaf are malformed. All patched with tests.
- Caller lens: Butler blank reply must stay an unusable halt row; Nash refusal must be a returned type (now `PhrasingError`, every caller migrated); Researcher must count a blank survey completion; one test asserted too little. All patched.
- Boundary lens: kernel pin updated through `scripts/repin.py --apply --story 32.1`; replay readers stay `Unrecorded`; explicit temperatures are untouched by the migration.
- Planted red: removed Butler's refusal; `butler_empty_incomplete_is_typed_not_a_parse_error` failed (exit 101). Restored byte for byte.

## Verification

- Final focused run: 132 test results ok across domain, providers, six Spirits, eval, bench, kernel inference and 10 `maos-bin` targets; all eight named filters ran at least one test. `check-kernel-baseline` and `kloc-check` pass.
- First scoped `prepush` rejected seven `maos verify` cases because the installed I9 scan record still named the previous kernel set. Re-ran `xtask check-empty-kernel --json` (zero violations; the kernel edit is test-only), then refreshed the record's kernel set hash and manifest digest without changing the scan policy or verifier. The 17 corpus unit cases and 8 `verify_25_1` integration cases passed.
- Required: scoped `prepush` and the exact `main` CI run before closure.

**Commands:**
- `cargo test --locked --offline -p maos-providers --lib thinking_aware_sampling`, `thinking_only_incomplete_preserves_usage`; `-p researcher --lib researcher_survey_rejects_empty_incomplete_after_usage`; `-p butler --lib butler_empty_incomplete_is_typed_not_a_parse_error`; `-p orchestrator --lib orchestrator_empty_incomplete_is_typed_not_a_parse_error`; `-p maos-spirit-hello --lib hello_empty_incomplete_is_an_error_not_an_empty_introduction` -- each filter runs at least one test.
- `xtask check-kernel-baseline`, `check-ticket-tree`, scoped `xtask prepush --json`, then exact `main` CI.
