---
id: 2
type: story
title: "The needs-you inbox"
parent: epic-24-multi-operator-control-plane-w9
covers: [R2]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: [1]
refined: false
hitl: false
risk: medium
---

# The needs-you inbox

## Description
The needs-you inbox — closes FR71 (inbox).

## Requirements
Verify: Original AC1–AC2 hold; `cargo test -p maos-bin --test operator_plane_24` passes.

Criteria as recorded in the archived epic (section `24-2-needs-you-inbox`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): `maosctl inbox` lists pending halts, skills, re-pins, approvals and budget halts, each with its decision verb.
2. AC2: `--watch` polls.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: Three separate lists and no live halt read; the only halt route is ["v1","halts",halt_id,"resolve"] (crates/maos-control/src/lib.rs:1247).

## References
- parent — _bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9.md, Requirements R2
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md, section 24-2-needs-you-inbox
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 24-2-needs-you-inbox

## Notes
- Original size M; kernel-Δ forecast 0.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): halt resolve route now crates/maos-control/src/lib.rs:1449 (was :1247). No `inbox` verb exists. Still open.
