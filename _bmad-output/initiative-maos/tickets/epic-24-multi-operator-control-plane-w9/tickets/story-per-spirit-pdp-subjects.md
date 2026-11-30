---
id: 5
type: story
title: "Per-Spirit PDP subjects"
parent: epic-24-multi-operator-control-plane-w9
covers: [R5]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: [1]
refined: false
hitl: false
risk: medium
---

# Per-Spirit PDP subjects

## Description
Per-Spirit PDP subjects — closes runbook docs/runbooks/ent-1-enterprise-daemon-posture.md:181 ("PDP subject granularity is per-posture").

## Requirements
Verify: Original AC1–AC1 hold; `cargo test -p maos-bin --test operator_plane_24` passes.

Criteria as recorded in the archived epic (section `24-5-per-spirit-pdp-subjects`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): a governed collective operation is evaluated with the originating Spirit as subject and the principal's attributes in context.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: principal_attributes exists on the request (crates/maos-domain/src/ports/policy_decision.rs:112) and is not modeled into Cedar (crates/maos-pdp/src/adapter.rs:75-76).

## References
- parent — _bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9.md, Requirements R5
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md, section 24-5-per-spirit-pdp-subjects
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 24-5-per-spirit-pdp-subjects

## Notes
- Original size M; kernel-Δ forecast 0.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): crates/maos-domain/src/ports/policy_decision.rs:112 and crates/maos-pdp/src/adapter.rs:75-76 unchanged (principal_attributes still not modeled into Cedar); the runbook limit moved to docs/runbooks/ent-1-enterprise-daemon-posture.md:205 (was :181). Still open.
