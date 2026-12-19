---
id: 1
type: story
title: "Reasoning intent and Applied reach every caller"
parent: epic-32-reasoning-intent-and-replay
covers: ["R1"]
context: ["xtask/model-profiles.toml", "tests/judge-config.toml"]
after: ["31.5"]
refined: true
hitl: false
risk: high
---

# Reasoning intent and Applied reach every caller

## Description

Use 31.5's validated selection to distinguish intent from what the driver actually sent. A caller must not treat an incomplete reply as a usable answer or lose its cost.

## Requirements

- **R1 — Intent:** The caller shall express reasoning and determinism preferences within its existing total token ceiling.
- **R1 — Resolution:** The provider shall resolve thinking before sampling.
- **R1 — Evidence:** The provider shall expose the applied settings, profile source and any permitted degradation for the actual exchange.
- **R1 — Refusal:** If required thinking-off behavior is unavailable, then the provider shall refuse judge and short-classifier requests before transport.
- **R1 — Accounting:** The accounting path shall count validated usage once, including any reasoning tokens already counted in the total.
- **R1 — Breakdown:** If the provider omits a reasoning breakdown, then MAOS shall leave that breakdown unknown.
- **R1 — Exhaustion:** When thinking exhausts the cap before text, the provider shall return an incomplete outcome with usage.
- **R1 — Truncation:** When the provider signals truncation after producing text, the driver shall preserve the incomplete status even for parseable text.
- **R1 — Malformed response:** If token counts or text blocks are malformed, then the driver shall retain the existing malformed-response refusal.
- **R1 — Consumption:** If a reply is blank or explicitly incomplete, then each caller shall reject it after accounting and before parsing or acting.
- **R1 — Replay:** If a replay lacks observed settings, then the caller shall receive an unrecorded result with a reason.

## Invariants & Boundaries

Keep current limits, refusal and disclosure surfaces, provider identity checks and historical evidence. No new kernel error, log schema, API version or cassette format. 32.2 owns judge report migration. Stop for a separate decision if a kernel edit is necessary.

## Verification

| Case | Input | Expected observable output | Check |
|---|---|---|---|
| R1 | Thinking enabled, off required but unavailable, permitted near-off | Sampling follows thinking; mandatory off refuses before sending; degradation is visible | Inspect request capture and applied decision |
| R1 | Thinking-only cap; output total includes reasoning; missing breakdown control | Incomplete with usage; total charged once; absent breakdown stays unknown | Observe usage and cost, not just the response |
| R1 | Empty, whitespace and explicitly incomplete nonempty text at each caller | No successful survey, introduction, proposal, decision, signal, phrasing or verdict | Observe all seven public outcomes and applicable context counters |
| R1 | Anthropic wire fixture with `max_tokens` stop, valid proposal text and usage | Driver preserves truncation, usage charged once, Butler takes no action | Send through the provider parser and caller, not a constructed response |
| R1 | Complete control and historical replay | Existing answers remain usable; replay does not invent observed settings | Compare live-shaped offline fixture with replay |

Verify: Add `cargo test --locked --offline -p maos-providers --test reasoning_outcomes` and `cargo test --locked --offline -p researcher -p maos-spirit-hello -p butler -p orchestrator -p mira -p nash -p maos-eval --lib incomplete_after_usage`. Require a nonzero matching witness in **each** package. Run the cost regression `cargo test --locked --offline -p maos-bin --test model_attribution_cost_f1` with the incomplete fixture.

## References

- Parent — [Reasoning intent, Applied and replay](../epic-32-reasoning-intent-and-replay.md#requirements), R1 and Constraints.
- Caller inventory — [Post-GA preflight](../../epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md), S4.
- Inputs — `xtask/model-profiles.toml`, `tests/judge-config.toml`.

## Notes

- High risk: a parseable fragment can trigger an action. As a negative control, supply valid-looking structured text marked incomplete and prove the downstream action count stays zero.
