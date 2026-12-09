---
id: 1
type: story
title: "Concurrent Worker fan-out"
parent: epic-26-worker-fleet-w11
covers: [R1]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: [epic-25-proof-you-can-run-w10]
refined: true
hitl: false
risk: high
---

# Concurrent Worker fan-out

## Description
Concurrent Worker fan-out — closes NFR-Perf-8.

## Requirements
Verify: Original AC1–AC3 hold; `cargo test -p maos-journey-test --test journey_fleet` passes.

1. **AC1 — bounded fan-out (R1).** Given a topology with more declared-independent epic sections than slots, when the operator runs `maos run <topology> --epic <file> --parallel N`, independent Workers overlap without exceeding N; at N = 1 they run in the existing file order. This criterion creates the `journey_fleet` exit above.
2. **AC2 — no lost work (R1).** Given 50 declared-independent sections and the fixture CLI, when run at N = 50, every expected task has its own completion exactly once. Record elapsed latency; there is no latency threshold.
3. **AC3 — dependent input (R1).** Given a dependent section interleaved with independent work, when its predecessor finishes, the dependent's dispatch carries that predecessor's prior distillate, not another Worker's result.

## Boundaries
Preserve operator principal × verb × target authorization (24.1), the governed Spirit subject (24.5), and budget reservations and attribution (24.6) under overlap. Do not extend those stories' claims to Worker-origin door credentials or reconciled provider spend. Keep the parent epic's lane rules, decision 2 and exclusions.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11.md, Requirements R1
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, section 26-1-concurrent-worker-fanout
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 26-1-concurrent-worker-fanout

## Notes
- Original size L; kernel-Δ forecast 0.
- Decision (operator, 2026-12-10): only explicitly marked roots opt out of the previous ordinal dependency; see D-26-1-01 and corrected HEAD anchors in the [build plan](story-concurrent-worker-fanout-plan.md).
- Waits on epic-25-proof-you-can-run-w10 because: the E25 retrospective and recorded closure gate dispatch; a provisioned T3 no-skip witness is an accepted residual, not another prerequisite.
- High-risk check: overlap two distinct governed subjects; the denied worker must neither take its sibling's capability nor charge its budget.
