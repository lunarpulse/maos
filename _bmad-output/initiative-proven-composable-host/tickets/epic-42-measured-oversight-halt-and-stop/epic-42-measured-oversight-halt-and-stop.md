---
type: epic
title: "Measured oversight: halt and stop"
parent: initiative-proven-composable-host
covers: [R8]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: high
---

# Measured oversight: halt and stop

## Description

The operator has numbers for halting and stopping. This is E42 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

The operator has numbers for halting and stopping.

## Done when

- OKR-5 reads Passable or better: halt precision and recall are published for one Spirit on a golden set declared in advance, with the over-halting rate on solvable tasks published beside them; OKR-6 reads Passable or better: the measured end-to-end stop P99 is published beside its declared bound.
- Every control in the failure-mode table at this epic's exit has its declared failure mode proven by fault injection; a control added later is proven by the epic that adds it (spine AD-11).
- This epic's kernel ledger nets to zero at its exit (spine AD-1).

## Boundaries

- Carrying a halt to remote callers belongs to E39.
- Task durability belongs to E43.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R8)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E42)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-11, AD-12, AD-13)

## Notes

- Open question: which benchmark, its licence and what counts as a reference Spirit, with no spend before (PRD OQ-5); whether the 100 ms band is reachable (spine SQ-1).
