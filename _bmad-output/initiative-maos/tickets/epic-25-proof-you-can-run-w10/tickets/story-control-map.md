---
id: 2
type: story
title: "Control map"
parent: epic-25-proof-you-can-run-w10
covers: [R2]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml"]
companions: []
after: []
refined: false
hitl: false
risk: low
---

# Control map

## Description
Control map — closes NFR-Comp-6.

## Requirements
Verify: Original AC1–AC2 hold; `maos verify --offline` passes.

Criteria as recorded in the archived epic (section `25-2-control-map`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): docs/compliance/control-map.md adds EU AI Act record-keeping and human oversight, ISO/IEC 42001, NIST AI RMF and AIUC-1; each row names the mechanism, the invariant or gate, the evidence command and what the operator still owns. Clause numbers are read from the primary texts at creation (lane rule 4).
2. AC2: an in-crate test enforces NFR-Comp-6.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: STABILITY.md:77-83 maps SOC 2, ISO 27001 and FedRAMP only.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10.md, Requirements R2
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md, section 25-2-control-map
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 25-2-control-map

## Notes
- Original size S–M; kernel-Δ forecast 0.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): the compliance table moved to STABILITY.md:88-90 (was :79-83), still SOC 2, ISO 27001 and FedRAMP only. docs/compliance/ exists with cna-registration.md and eccn-classification.md; control-map.md absent; no EU AI Act, ISO/IEC 42001, NIST AI RMF or AIUC-1 rows. Still open.
