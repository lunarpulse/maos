---
id: 4
type: story
title: "Worker workspace size cap"
parent: epic-26-worker-fleet-w11
covers: [R4]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md"]
companions: []
after: []
refined: false
hitl: false
risk: low
---

# Worker workspace size cap

## Description
Worker workspace size cap — closes RELEASE-HOLDS row 20.

## Requirements
Verify: Original AC1–AC1 hold; `cargo test -p maos-journey-test --test journey_fleet` passes.

Criteria as recorded in the archived epic (section `26-4-worker-workspace-size-cap`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): as RELEASE-HOLDS row 20 specifies, with its proven-red vector.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: Row 20: Worker workspaces are not size-capped (Story 19-3; rulings r19_3_disk, r19_3_hold_kind).

## References
- parent — _bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11.md, Requirements R4
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md, section 26-4-worker-workspace-size-cap
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 26-4-worker-workspace-size-cap
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/RELEASE-HOLDS.md

## Notes
- Original size S–M; kernel-Δ forecast 0.
- The criterion is defined by reference to RELEASE-HOLDS row 20; refinement must restate it as concrete, checkable criteria from that row.
- Unknown: Pulled forward by operator 2026-11-30 into the next bundled release (no E25 wait). Refinement must restate RELEASE-HOLDS row 20 (RELEASE-HOLDS.md:98 on main) as concrete checkable criteria with its proven-red vector and preflight in place of the E25 retrospective.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): RELEASE-HOLDS row 20 now RELEASE-HOLDS.md:98 (was :94); still open.
