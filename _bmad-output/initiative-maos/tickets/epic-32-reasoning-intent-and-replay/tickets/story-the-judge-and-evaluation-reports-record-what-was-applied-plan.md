---
title: 'The judge and evaluation reports record what was applied'
type: feature
ticket: 2
created: '2026-12-17'
status: built
baseline_revision: '6f5bbfed6cae6b7e0b3b7f7b56ec7f7eef536a8c'
route: full
route_source: auto
risk: high
review: thorough
review_source: auto
lenses_ran: [judge-call-path, gate-and-report-readers]
review_loop_iteration: 1
followup_review_recommended: false
context: ['{project-root}/docs/testing/proof-contract.md']
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** The judge asks for a hard temperature and the evaluation report claims whether it was applied by guessing from a model list; an empty or cut-off judge reply is refused only as a generic invalid verdict.

**Approach:** The judge asks for greedy decoding as an intent. Each live judge response's recorded `Applied` is folded into `judge_temperature_applied` (`true`, `false`, or `null` with a reason) in the distill sidecar and report line. The gate requires the greedy intent instead of a hard temperature, and an empty or capped judge reply is refused with a stable reason.

## Boundaries & Constraints

**Always:** `null` is truthful: a replayed or unrecorded run never claims `true` or `false`. Reasons: `replay`, `unrecorded`, `mixed`. A bool never carries a reason; `null` always does. Historical sidecars, cassettes, results lines and frozen packets stay readable and byte-identical; the reason key is optional when reading history. Judge request bytes for sampling models are unchanged (0.0 sent where the model allows it). Pin refusal happens before any paid call.

**Never:** Kernel edits. Cassette schema change or relabeling old captures (32.3, 32.4). Rewriting committed fixtures or frozen packets. New dependencies, features, env vars or WIT. Live calls or spend.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Sampling model, record run | Every judge response `Recorded`, sampling `Sent` | `true`, reason `null` | None |
| Thinking model, record run | Every response `Recorded`, sampling `Omitted` | `false`, reason `null` | None |
| Mixed | Some `Sent`, some `Omitted` across all passes | `null`, reason `mixed` | None |
| Unrecorded | Any response `Unrecorded` (non-Anthropic or test router) | `null`, reason `unrecorded` | None |
| Replay / no judge calls | Cassette or judge-only replay | `null`, reason `replay` | None |
| Empty or capped judge reply | Blank text, or blank at the token cap | Refused with a stable reason that never echoes text | Reason names empty vs incomplete |
| Historical line | Bool, no reason key | Accepted by report readers | Reason required only for `null` in new lines |

</intent-contract>

## Code Map

- `crates/maos-eval/src/distill_replay.rs` -- `judge_request` (PreferGreedy, drop hard temperature), `judge_reply_verdict` (outcome refusal), applied fold, `live_verdicts` writes `judge_temperature_applied` plus `judge_temperature_applied_reason`; add `#[cfg(test)]` tests.
- `crates/maos-bench/src/distill_eval.rs` -- collect `response.applied` for EVERY judge response (all passes), fold, write the same value to sidecar and result line; drop the profile-inferred boolean but keep the pre-spend pin refusal.
- `xtask/src/check_judge_config.rs`, `xtask/src/corpus_types.rs`, `tests/judge-config.toml`, gate fixtures and tests -- `determinism = "prefer-greedy"` required; `temperature`, `top_p`, `seed` optional (checked as today only when present).
- `xtask/src/eval_report.rs` -- accept `judge_temperature_applied_reason` (string iff null; optional for history); tolerance in the re-derivation comparison.
- Do not touch: `tests/fixtures/spirit-eval-28-4`, committed sidecars/cassettes, cassette schema (`crates/maos-bin/src/cassette_replay.rs`), kernel.

## Tasks & Acceptance

**Execution:**
- [x] Judge request, outcome refusal, applied fold and sidecar/report keys.
- [x] Gate and report readers for the new contract with history tolerated.
- [x] Tests with the exact verify filter names; update tests that pinned the old contract.

**Acceptance Criteria:**
- Given an empty or capped judge reply, when decoded, then it is refused with a stable reason that does not echo text.
- Given judge responses with unrecorded or mixed applied settings, when the sidecar is written, then `judge_temperature_applied` is `null` with reason `unrecorded` or `mixed`; replay is `null` with `replay`.
- Given the gate, when a row carries `determinism = "prefer-greedy"` without temperature, top_p or seed, then it passes; a row without determinism fails.
- Given historical lines with a bool and no reason, when the report runs, then they are accepted unchanged.

## Implementation Notes

- Decision (2026-12-17, delegated): reason vocabulary `replay`, `unrecorded`, `mixed`; stored in a sibling key `judge_temperature_applied_reason`, `null` when the value is a bool.
- Decision (2026-12-17, delegated): `determinism = "prefer-greedy"` is the required gate field; `temperature`, `top_p`, `seed` become optional informational fields, still validated when present. Historical consumers distinguish by key presence.

## Plan Change Log

## Review Triage Log

### 2026-12-17 - Independent review, round 1 (fallback model)

- The OpenAI-family reviewers were unavailable (provider usage limit), so two fresh Anthropic reviewers that did not write the change reviewed it; the cross-family requirement is recorded as not met for this story.
- Judge lens: non-Anthropic drivers dropped the 0.0 once the judge stopped sending a hard temperature (OpenAI/Kimi, Gemini and Ollama now map greedy intent to 0.0, explicit temperature wins); no test proved every pass is folded (added a k=2 mixed/unrecorded test).
- Gate lens: the reason-fits-value rule ran only on distill lines, so judge-only lines accepted bad pairs (helper `reason_fits_value` now runs on both paths; dead branch removed).
- Planted red: made `Empty` pass through the judge outcome match; `judge_empty_incomplete_is_refused_with_reason` failed (exit 101). Restored byte for byte.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-eval --lib judge_empty_incomplete_is_refused_with_reason`; `-p maos-bench --lib judge_unrecorded_applied_is_null`; `-p xtask --test check_judge_config_integration`; `-p maos-bin --test eval_distill_18_3`; `-p maos-bin --test eval_spirit_replay_28_4`; xtask spirit-eval protocol and gate unit tests; each filter runs at least one test.
- `xtask check-judge-config`, `check-ticket-tree`, scoped `xtask prepush --json`, then exact `main` CI.
