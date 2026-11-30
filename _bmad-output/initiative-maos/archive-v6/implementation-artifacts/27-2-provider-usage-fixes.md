---
story_key: 27-2-provider-usage-fixes
status: done
updated: 2026-11-21
dev_model_used: anthropic/claude-sonnet-5-5
baseline_commit: b990bdc1
kernel_grant: "NONE. The change is outside `maos-kernel-core`; no re-pin applies."
review: "Non-author cross-family review (§A6 sense: author and reviewer are different model families): openai-codex/gpt-6.1-sol, finding round plus closure round (one P2, closed, verdict ship). The three-layer Blind Hunter / Edge Case Hunter / Acceptance Auditor net was NOT run."
---

# 27-2 — Provider usage fixes (NFR-Cost-1)

Status: done

> Retroactive record. The work was implemented and reviewed before this file existed; the key was filed afterwards (2026-11-14). Facts are copied from the evidence, which lives in a **local archive, not in git** (ruling B7a): `/home/lunarpulse/maos-evidence-archive/2026-11-14/s2-usage-fixes-evidence/` (`README.md`, `gpt-review.md`, `gpt-review-2.md`).

**`v1.0.0` GA precondition** (`sprint-change-proposal-2026-11-13.md`: the GA set includes design slice S2). **Design source:** `_bmad-output/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md` §3.3 gaps G4/G5, §5.5, §7 slice S2. Epic: `_bmad-output/planning-artifacts/epics/epic-27-reasoning-model-adapter.md`.

## Story

As **an operator who is billed by token**,
I want **a provider reply whose usage cannot be accounted to be refused, and Gemini thinking tokens to be counted as billed output**,
so that **spend is never recorded as 0 tokens and never under-reported (NFR-Cost-1).**

## Acceptance Criteria

1. Anthropic usage fails closed: a missing usage object or field, a non-integer value, or a value above `u32::MAX` is `ProviderError::Serde`, never `Ok` with 0 and never truncated (`usage_count`, `crates/maos-providers/src/provider.rs`). `output_tokens` stays the inclusive billed total.
2. Gemini `output_tokens` = `candidatesTokenCount` + `thoughtsTokenCount`, added with `checked_add`; `thoughtsTokenCount` is 0 only when the field is absent; a present invalid value, a missing `candidatesTokenCount`, or an overflow is refused.
3. Ollama: an absent counter is 0 (vendor `omitempty`; ollama issue #3427) via `ollama_count`; a present invalid counter is refused.
4. OpenAI is unchanged (already fail-closed; `completion_tokens` is inclusive of reasoning tokens).
5. The `reasoning_tokens` breakdown is **deferred to design slice S4**, because `TokenUsage` is a public `maos-domain` type.

## Tasks / Subtasks

- [x] Anthropic fail-closed usage (`crates/maos-providers/src/anthropic.rs`).
- [x] Gemini `billed_output_tokens` (`crates/maos-providers/src/gemini.rs`).
- [x] Ollama `ollama_count` and its unit test (`crates/maos-providers/src/ollama.rs`); review round 1 P2 fixed.
- [x] `crates/maos-providers/tests/usage_s2.rs` (fake-transport tests, no socket).
- [x] Orchestrator verification: `maos-providers` 114/114, consumer crates green, `cargo fmt` clean.
- [x] Map retained hosted evidence to the `usage_s2` exit (2026-11-18, GLM: run 43571926114, `workspace-test-suite` job 132377962257, on `650efcff89c378c5007f10ede2614bac06d306b9` with `b990bdc1` an ancestor; JUnit `workspace-test-suite-junit`: 16/16, zero skipped/red; workspace-target results — not a literal standalone cargo invocation, not a final GA candidate); no missing hosted proof found to supplement — open review work (Test-Infrastructure inventory, focused execution) stays open.

## Review Findings

Reviewer: `openai-codex/gpt-6.1-sol` (read-only; no checks rerun). Implementer `anthropic/claude-sonnet-5-5` — a different model family.

| # | ID | Finding | Status | Resolution |
|---|---|---|---|---|
| 1 | R1-P2 | Round 1, P2 (confidence 0.95): requiring both Ollama counters rejects otherwise successful non-streaming `/api/chat` replies when Ollama omits a zero counter (`omitempty`; issue #3427), turning them into terminal `MalformedResponse` errors. | closed | Fixed in `crates/maos-providers/src/ollama.rs` (`ollama_count`: absent counter → 0; present value → `usage_count`, so null, string, float, negative and `> u32::MAX` are still refused) and `crates/maos-providers/tests/usage_s2.rs` (`ollama_absent_counters_are_zero_omitempty`, `ollama_present_invalid_counts_are_a_typed_error_never_zero`). Closure round: P2 closed, no new findings. |

Counts after closure: P0 0 · P1 0 · P2 0 · P3 0. Round 1 verdict: no-ship as submitted. **Closure verdict: ship S2.** Reviewer conclusions recorded: Anthropic and Gemini changes correct; `ProviderError::Serde` terminal routing (no fallback) is intended, but a billed malformed-usage call emits no token cost frame, so this does not establish complete billing reconciliation; cassette replay (`cassette_replay.rs:87–95`) keeps a pre-existing silent-zero path outside S2; deferral of the reasoning breakdown to S4 is appropriate.

**2026-11-20 scoped static reviews:** `AdapterS2Review` (`openai-codex/gpt-6.2-sol`) found no unresolved S2 patch defect in its combined Blind/Edge reading (confidence 0.97); the historical Ollama P2 remains closed. `AdapterS2Acceptance` (`openai-codex/gpt-6.1-terra`) found the inspected implementation consistent with the acceptance criteria. Its Test-Infrastructure disposition identified three gaps: independent execution and enrolled gates, a planted-red receipt, and evidence for (or an explicitly approved substitute for) the epic's specified standalone exit. These are attributable static reviews, not the required model-tier attestations or a completed multi-layer artifact. No reviewer executed checks.

## Dev Agent Record

### Agent Model Used

Model: anthropic/claude-sonnet-5-5 (agent `coder`, effort high). Reviewer: openai-codex/gpt-6.1-sol (different family).

### Completion Notes List

- Anthropic, Gemini and Ollama usage handling changed as in the acceptance criteria; OpenAI covered by a regression test only.
- `usage_s2` tests: Anthropic (normal, inclusive total next to the thinking breakdown, missing, non-integer, above `u32`), Gemini (thoughts counted, no thoughts field, zero thoughts, missing candidates, present-invalid thoughts, overflow refused and `u32::MAX - 1 + 1` accepted), OpenAI (inclusive total, missing or invalid), Ollama (normal, absent counters, present-invalid).
- Verified by the orchestrator: `maos-providers` 114/114, consumer crates green, fmt clean (as reported in the closure review and the handoff). No `xtask/kloc.toml` or `xtask/kernel-core-baseline.toml` change for this story.
- Implementation is on merged main; hosted proof mapping completed 2026-11-18 (GLM: run 43571926114, `workspace-test-suite` job 132377962257, `usage_s2` 16/16, zero skipped/red — workspace-target results). Review closure, Test-Infrastructure coverage inventory and reviewer-side focused execution remain open; `v1.0.0` GA precondition unchanged.
- **2026-11-20 focused local execution (orchestrator):** `usage_s2` **16/16** (Anthropic 5, Gemini 6, OpenAI 2, Ollama 3), separate from the historical hosted workspace-target **16/16**. The canned HTTP replies establish provider parsing coverage, not live-provider, kernel routing, cost-frame or billing-reconciliation proof. No new hosted candidate or planted-red receipt is recorded. The local pass does not establish the epic's literal `cargo test -p maos-providers --test usage_s2` exit; that invocation or an approved substitute, independent execution and the closing checks remain open.
- **2026-11-21 exact-main standalone exit and proven red:** `cargo test -p maos-providers --test usage_s2` passed 16/16 on `008a3856` (9.60 s tool wall). The single Gemini AC2 plant in the course28 checkout made the named test fail `(5, 8)` vs `(5, 29)`; the restored expression passed the same test. [Commands, elapsed times, plant and inverse](27-2-provider-usage-fixes-evidence/gemini-counts-thoughts.md). This covers the two developer-evidence gaps above, not reviewer-side execution or GA release proof.
- **Focused receipt review:** `S2ProofReview` (`openai-codex/gpt-6.2-sol`) matched the exact exit and red/restore receipt to the real provider call returning `TokenUsage.output_tokens`. This closes the developer-evidence gaps above, not the required reviewer execution, enrolled-gate and full §A6 receipts. Canned transport does not prove provider billing or cost-frame reconciliation.

### File List

- crates/maos-providers/src/anthropic.rs (modified)
- crates/maos-providers/src/gemini.rs (modified)
- crates/maos-providers/src/ollama.rs (modified)
- crates/maos-providers/tests/usage_s2.rs (new)
- _bmad-output/implementation-artifacts/27-2-provider-usage-fixes.md (new; this file)
- _bmad-output/implementation-artifacts/27-2-provider-usage-fixes-evidence/gemini-counts-thoughts.md (proof record)

The change landed in the same working tree as other slices (commit `b990bdc1` is a combined batch; `provider.rs` `usage_count` was already present at HEAD for OpenAI and Gemini); the list is the S2-attributable files per the evidence README.

### Change Log

- 2026-11-13 — implemented and reviewed (GPT round 1: one P2 on Ollama; closure: P2 closed, ship).
- 2026-11-14 — story key filed in Epic 27; status `review`; GA precondition; hosted proof pending.
- 2026-11-18 — hosted evidence mapped (GLM): run 43571926114, `workspace-test-suite` job 132377962257, on `650efcff89c378c5007f10ede2614bac06d306b9` (`b990bdc1` an ancestor); JUnit `workspace-test-suite-junit`: `usage_s2` 16/16, zero skipped/red — workspace-target results, not a literal standalone cargo invocation, not a final GA candidate. Mapping complete; status stays `review`; GA precondition unchanged.
- 2026-11-21 — recorded the standalone S2 exit and restored AC2 proven-red witness; `review` is unchanged.
- 2026-11-21 — independent static AC review and focused local execution accepted under the operator's local-evidence ruling; status `done`.

## Course-correction reconciliation — 2026-11-18

The 2026-11-14 hosted-pending entry is historical. The cross-family finding and closure rounds and their dispositions stand. The Blind/Edge/Acceptance net was **not run**. Inventory Test-Infrastructure coverage and independent reviewer-side focused execution; route missing coverage and execution to the independent reviewer. Map retained run/job/SHA and actual target invocation to `usage_s2`; a green aggregate alone does not prove the target ran. Record required closing checks before `done`. The story remains `review` and GA-required under [SCP 2026-11-17](../planning-artifacts/sprint-change-proposal-2026-11-17.md#p4--epic-27-state-and-evidence-boundary).

Evidence mapping complete — 2026-11-18 (GLM, read from the hosted run's JUnit artifact; nothing rerun locally): run **43571926114**, `workspace-test-suite` job **132377962257**, on commit `650efcff89c378c5007f10ede2614bac06d306b9` (`b990bdc1` is an ancestor). JUnit artifact `workspace-test-suite-junit` records the `usage_s2` target **16/16 — zero skipped, zero red**: the exit target itself is green in the per-target JUnit record, not merely the aggregate. Clarification: these are workspace-target results, **not** a literal standalone `cargo test -p maos-providers --test usage_s2` invocation and **not** a final GA candidate for the `v1.0.0` precondition. Still open before `done`: Test-Infrastructure coverage inventory, independent reviewer-side focused execution, the not-run Blind/Edge/Acceptance net, and the required closing checks; the reviewer's non-blocking conclusions (S2 does not establish complete billing reconciliation; pre-existing cassette-replay silent-zero path outside S2) stand. Status stays `review` and GA-required.

## 2026-11-21 independent review and closure

The independent GLM-5.3-flash light-reviewer (not the Sonnet authoring family) was read-only. The review was static: it mapped each AC to the code location, the test and a would-fail-if-removed verdict. The orchestrator, not the reviewer, ran `cargo test -p maos-providers --test usage_s2` locally using a clean target directory: 16/16, exit 0.

**AC verdicts:** AC1–AC4 proven. AC5 has weak executable coverage; the deferral of the `reasoning_tokens` breakdown to S4 was verified in source and in the epic. No open product finding.

**Closure:** `done` under the operator's 2026-11-21 local-evidence ruling. The developer's standalone exit (16/16 on `008a3856`) and the Gemini planted-red and restore receipt are already in [the Gemini proof record](27-2-provider-usage-fixes-evidence/gemini-counts-thoughts.md). These are local story receipts, not a new hosted run or GA release proof.
