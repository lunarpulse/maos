---
type: epic
title: "Durable tasks and checked ordering"
parent: initiative-proven-composable-host
covers: [R9]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: medium
---

# Durable tasks and checked ordering

## Description

An accepted task survives a restart, and the orderings that claim rests on are checked by machine. This is E43 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

An accepted task survives a restart, and the orderings that claim rests on are checked by machine.

## Done when

- OKR-7 reads Passable or better: 100% of accepted tasks get an explicit outcome and none is duplicated in the crash-injection suite; OKR-1's two idempotency holes are closed.
- A model checker passes log-before-deliver and idempotent acceptance before the store design is final, the proof boundary is written down, and operator policy changes pass Cedar symbolic analysis.

## Boundaries

- Remote callers' view of task states belongs to E39.
- The stop bound over a task belongs to E42.
- Checkpoints over the log belong to E36.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R9)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E43)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-8, AD-9, AD-10)

## Notes

- Open question: which interrupted tasks may be re-run and what must not happen twice (PRD OQ-9, OQ-17); whether fifteen stories is one epic (PRD OQ-16).
