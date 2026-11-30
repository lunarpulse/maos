---
id: 6
type: story
title: "Budgets as policy"
parent: epic-24-multi-operator-control-plane-w9
covers: [R6]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: [1, "27.2"]
refined: false
hitl: false
risk: medium
---

# Budgets as policy

## Description
Budgets as policy — closes FR73, NFR-Cost-2.

## Requirements
Verify: Original AC1–AC3 hold; `cargo test -p maos-bin --test operator_plane_24` passes.

Criteria as recorded in the archived epic (section `24-6-budgets-as-policy`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): a policy file declares budgets; a reconciler sums cost frames and on breach adds a per-Spirit deny for inference through PolicyTable::update() and raises a halt.
2. AC2: an authorized override raises the budget and writes the approval row.
3. AC3: the overshoot bound is stated and tested.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: PolicyTable::update() (crates/maos-kernel-core/src/capability/cap_policy/mod.rs:251) replaces the operator policy whose per_spirit_capability_deny (:42) is read at :141-144.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9.md, Requirements R6
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md, section 24-6-budgets-as-policy
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 24-6-budgets-as-policy

## Notes
- Original size M; kernel-Δ forecast 0; writes its part of the ADR-046 amendment.
- Spend figure comes from 27.2 (done in the archived tracker); a dependency edge is not proof that cost frames are sufficient for this AC.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): PolicyTable::update() now crates/maos-kernel-core/src/capability/cap_policy/mod.rs:284 (was :251); field per_spirit_capability_deny still :42; read now :176 (was :141-144). 27.2 is done. Still open.
