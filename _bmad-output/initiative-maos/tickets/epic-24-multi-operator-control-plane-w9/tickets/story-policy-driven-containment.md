---
id: 4
type: story
title: "Policy-driven containment"
parent: epic-24-multi-operator-control-plane-w9
covers: [R4]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: [1]
refined: false
hitl: false
risk: medium
---

# Policy-driven containment

## Description
Policy-driven containment — closes FR74.

## Requirements
Verify: Original AC1–AC3 hold; `cargo test -p maos-bin --test operator_plane_24` passes.

Criteria as recorded in the archived epic (section `24-4-policy-driven-containment`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): a rule file maps a signal and threshold to pause, a posture shift, a revocation or unload; a reconciler submits the command attributed policy:<rule>.
2. AC2: no rule, no action.
3. AC3: a drift fixture with a rule stops the Spirit within one reconcile interval.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: The Observer only notifies (spirits/observer/src/lib.rs:370-383 → NotificationEvent::AnomalyFlagged).

## References
- parent — _bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9.md, Requirements R4
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md, section 24-4-policy-driven-containment
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 24-4-policy-driven-containment

## Notes
- Original size M; kernel-Δ forecast 0.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): Observer is still notification-only: AnomalyKind and the AnomalyFlagged conversion remain at spirits/observer/src/lib.rs:370-383. Still open.
