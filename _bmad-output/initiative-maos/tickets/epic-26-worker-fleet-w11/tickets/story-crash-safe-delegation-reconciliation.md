---
id: 2
type: story
title: "Crash-safe delegation reconciliation"
parent: epic-26-worker-fleet-w11
covers: [R2]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md"]
companions: []
after: []
refined: true
hitl: false
risk: medium
---

# Crash-safe delegation reconciliation

## Description
Crash-safe delegation reconciliation — closes RELEASE-HOLDS row 10.

## Requirements
1. **AC1 — recover an accepted delegation (R2).** Given an authenticated j1 assignment durably `Written` on Host B, when B is killed before Worker spawn and boots again on the same store, then the original delegating Spirit on Host A receives a correlated `task.orphaned` without having to submit the task again. B does not re-dispatch the Worker. A log line or a `Duplicate` response is not delivery.

Verify with `cargo test -p maos-journey-test --test journey_fleet` (target owned by 26.1).

## Boundaries
Keep the digest-reply path, normal completed assignments, per-Spirit authorization and redaction unchanged. This is not general exactly-once execution or a fix for 24.5's replay window after receiver restart.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11.md, Requirements R2
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, section 26-2-crash-safe-delegation-reconciliation
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 26-2-crash-safe-delegation-reconciliation
- hold — RELEASE-HOLDS.md:90, delegation crash window (live row 10); archived provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md:91

## Notes
- Decision (operator 2026-11-30): pulled forward; no Epic 25 prerequisite. This story's plan supplies its own preflight.
- Decision (operator 2026-12-10, as recommended): deliver an authenticated orphan, not a re-dispatch. Story 19-6 handles an already-running local section Worker, not j1 receiver boot. See the [plan](story-crash-safe-delegation-reconciliation-plan.md) for measured cites and negative witnesses.
