---
type: epic
title: "Host foreign agents"
parent: initiative-proven-composable-host
covers: [R4]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: high
---

# Host foreign agents

## Description

An operator can run an agent MAOS did not define under policy and metering. This is E38 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

An operator can run an agent MAOS did not define under policy and metering.

## Done when

- OKR-3 moves toward Passable: one foreign agent runs governed on a Host, with every outbound call policy-checked and metered.
- The shared real-case golden set is committed before this epic's first story (spine AD-12), and the single manifest and WIT bump lands as its first story (spine AD-6).
- This epic's kernel ledger nets to zero at its exit (spine AD-1).

## Boundaries

- Being called from outside belongs to E39.
- Export and registry belong to E40.
- Skill and tool admission belongs to E41.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R4)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E38)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-6, AD-7, AD-12)

## Notes

- Open question: whether to wait for ACP v2 to freeze (PRD OQ-13); whether a container image fits the existing sandbox lock without kernel lines (spine assumption).
